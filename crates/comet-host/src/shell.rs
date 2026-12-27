//! The SSH server inside a phone's connection.
//!
//! The connection around it has proved who the phone is, so any sign-in is
//! taken, and the person need not turn on the system's own remote login.

use std::{collections::HashMap, net::SocketAddr, process::Stdio, sync::Arc, time::Duration};

use russh::{
    Channel, ChannelId, ChannelMsg, ChannelOpenFailure,
    keys::{PrivateKey, ssh_key::private::Ed25519Keypair},
    server::{self, Auth, ChannelOpenHandle, Config, Msg, Session},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, AsyncWriteExt, copy, copy_bidirectional},
    net::{TcpStream, UnixStream},
    process::Command,
};

/// Speaks SSH in `pipe` until the phone is done.
pub async fn serve(pipe: impl AsyncRead + AsyncWrite + Send + Unpin + 'static, from: SocketAddr) {
    let mut seed = [0; 32];
    // A key for this one conversation: nobody needs to know it again.
    if let Err(error) = std::io::Read::read_exact(&mut match std::fs::File::open("/dev/urandom") {
        Ok(file) => file,
        Err(error) => return log::error!("shell: {error}"),
    }, &mut seed)
    {
        return log::error!("shell: {error}");
    }
    let config = Config {
        keys: vec![PrivateKey::from(Ed25519Keypair::from_seed(&seed))],
        window_size: 2 << 20,
        maximum_packet_size: 65535,
        auth_rejection_time: Duration::ZERO,
        // The connection around it notices when the phone is gone.
        inactivity_timeout: None,
        ..Config::default()
    };
    match server::run_stream(Arc::new(config), pipe, Shell { from, open: HashMap::new() }).await {
        Ok(session) => {
            if let Err(error) = session.await {
                log::info!("shell: ended with {error}");
            }
        }
        Err(error) => log::warn!("shell: {error}"),
    }
}

/// A pipe to the shell of this computer, for the client in the same app. The
/// shell ends with the pipe. Needs a Tokio runtime.
pub fn here() -> tokio::io::DuplexStream {
    let (near, far) = tokio::io::duplex(1 << 20);
    tokio::spawn(serve(far, SocketAddr::from(([127, 0, 0, 1], 0))));
    near
}

struct Shell {
    from: SocketAddr,
    /// Channels that did not say yet what they are for.
    open: HashMap<ChannelId, Channel<Msg>>,
}

impl server::Handler for Shell {
    type Error = russh::Error;

    async fn auth_none(&mut self, _: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        self.open.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn channel_close(&mut self, channel: ChannelId, _: &mut Session) -> Result<(), Self::Error> {
        self.open.remove(&channel);
        Ok(())
    }

    async fn exec_request(&mut self, id: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        let Some(channel) = self.open.remove(&id) else { return session.channel_failure(id) };
        session.channel_success(id)?;
        let command = String::from_utf8_lossy(data).into_owned();
        tokio::spawn(run(channel, command, self.from));
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host: &str,
        port: u32,
        _: &str,
        _: u32,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let (host, port) = (host.to_owned(), port as u16);
        // Elsewhere: others go on while this one connects.
        tokio::spawn(async move { join(channel, reply, TcpStream::connect((host, port)).await).await });
        Ok(())
    }

    async fn channel_open_direct_streamlocal(
        &mut self,
        channel: Channel<Msg>,
        path: &str,
        reply: ChannelOpenHandle,
        _: &mut Session,
    ) -> Result<(), Self::Error> {
        let path = path.to_owned();
        tokio::spawn(async move { join(channel, reply, UnixStream::connect(path).await).await });
        Ok(())
    }
}

async fn join(channel: Channel<Msg>, reply: ChannelOpenHandle, to: std::io::Result<impl AsyncRead + AsyncWrite + Unpin>) {
    match to {
        Ok(mut to) => {
            reply.accept().await;
            let _ = copy_bidirectional(&mut channel.into_stream(), &mut to).await;
        }
        Err(_) => reply.reject(ChannelOpenFailure::ConnectFailed).await,
    }
}

/// Runs a command as `sshd` does: with the login shell, and little around it.
async fn run(channel: Channel<Msg>, command: String, from: SocketAddr) {
    let shell = login_shell();
    let mut start = Command::new(&shell);
    start.arg("-c").arg(&command).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for name in ["HOME", "USER", "LOGNAME", "TMPDIR", "SSH_AUTH_SOCK"] {
        if let Some(value) = std::env::var_os(name) {
            start.env(name, value);
        }
    }
    start
        .env("SHELL", &shell)
        .env("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin")
        .env("LANG", std::env::var("LANG").unwrap_or_else(|_| "en_US.UTF-8".into()))
        .env("SSH_CONNECTION", format!("{} {} 127.0.0.1 22", from.ip().to_canonical(), from.port()));
    if let Some(tmux) = crate::spare::at() {
        start.env("COMET_TMUX", tmux);
    }
    if let Some(home) = std::env::var_os("HOME") {
        start.current_dir(home);
    }
    // Its own group: what is meant for the app does not reach it.
    start.process_group(0);
    let (mut read, write) = channel.split();
    let mut child = match start.spawn() {
        Ok(child) => child,
        Err(error) => {
            let _ = write.make_writer_ext(Some(1)).write_all(format!("{shell}: {error}\n").as_bytes()).await;
            let _ = write.exit_status(127).await;
            let _ = write.eof().await;
            let _ = write.close().await;
            return;
        }
    };
    let (mut input, mut output, mut errors) =
        (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
    let (here, mut gone) = tokio::sync::oneshot::channel::<()>();
    let feeding = tokio::spawn(async move {
        // Dropped once the phone lets go of the command, or is gone itself.
        let _here = here;
        while let Some(message) = read.wait().await {
            match message {
                ChannelMsg::Data { data } => drop(input.write_all(&data).await),
                // The command then sees the end, too.
                ChannelMsg::Eof => break,
                ChannelMsg::Close => return,
                _ => {}
            }
        }
        drop(input);
        while !matches!(read.wait().await, None | Some(ChannelMsg::Close)) {}
    });
    let (mut out, mut err) = (write.make_writer(), write.make_writer_ext(Some(1)));
    tokio::select! {
        _ = async { tokio::join!(copy(&mut output, &mut out), copy(&mut errors, &mut err)) } => {}
        // What is written to a phone that is gone says nothing of it.
        _ = &mut gone => {}
    }
    // The command notices by its closed pipes.
    drop((output, errors));
    let status = child.wait().await;
    feeding.abort();
    let _ = write.exit_status(status.ok().and_then(|s| s.code()).unwrap_or(255) as u32).await;
    let _ = write.eof().await;
    let _ = write.close().await;
}

/// The one of the account, which the environment may not say.
pub(crate) fn login_shell() -> String {
    // SAFETY: the entry is read at once; a race with another reader could
    // only give the same account's.
    let known = unsafe {
        let entry = libc::getpwuid(libc::getuid());
        (!entry.is_null() && !(*entry).pw_shell.is_null())
            .then(|| std::ffi::CStr::from_ptr((*entry).pw_shell).to_string_lossy().into_owned())
    };
    known.filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
}
