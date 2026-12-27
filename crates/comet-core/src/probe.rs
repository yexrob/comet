//! Finds out what a computer offers, with one script and nothing installed.

use tokio::io::AsyncReadExt;

use crate::{Offer, Result, RexAt, Route, ssh::Ssh};

/// A login over SSH often has a shorter `PATH` than a terminal does, so the
/// usual homes of these programs are added.
pub const PATH: &str = r#"PATH="$PATH:$HOME/.local/bin:$HOME/bin:/opt/homebrew/bin:/usr/local/bin:/home/linuxbrew/.linuxbrew/bin:$HOME/.cargo/bin:$HOME/.nix-profile/bin:/run/current-system/sw/bin"; export PATH"#;

const SCRIPT: &str = r#"
say() { [ -n "$2" ] && printf '%s\t%s\n' "$1" "$2"; }
say os "$(uname -s)"
say home "$HOME"
say host "$( (scutil --get ComputerName || hostname) 2>/dev/null | head -n1)"
rex="$(command -v rex)"
[ -z "$rex" ] && for p in "$HOME/Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex"; do
  [ -x "$p" ] && rex="$p"
done
say rex "$rex"
for s in "$HOME/Library/Application Support/rex/server.sock" "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/rex/server.sock"; do
  [ -S "$s" ] && say rexsock "$s" && runs=rex
done
herdr="$(command -v herdr)"
say herdr "$herdr"
tmux="$(command -v tmux)"
# Comet brings a small one to a Mac: for when there is nothing else, and for as
# long as something is open in it.
if [ -z "$tmux" ] && [ -x "$COMET_TMUX" ]; then
  if [ -z "$runs$herdr" ] || "$COMET_TMUX" list-sessions >/dev/null 2>&1; then tmux="$COMET_TMUX"; fi
fi
say tmux "$tmux"
say mosh "$(command -v mosh-server)"
ts="$(command -v tailscale)"
[ -z "$ts" ] && [ -x /Applications/Tailscale.app/Contents/MacOS/Tailscale ] && ts=/Applications/Tailscale.app/Contents/MacOS/Tailscale
client="${SSH_CONNECTION%% *}"
if [ -n "$ts" ] && [ -n "$client" ]; then
  case "$client" in 100.*|fd7a:115c:a1e0:*)
    say peer "$(TAILSCALE_BE_CLI=1 "$ts" status 2>/dev/null | awk -v ip="$client" '$1 == ip' | head -n1)" ;;
  esac
fi
exit 0
"#;

/// A `paired` computer shows its screen itself.
pub async fn probe(ssh: &Ssh, paired: bool) -> Result<Offer> {
    let script = format!("{PATH}\n{SCRIPT}");
    let (text, screen) = tokio::join!(ssh.script(&script), async { paired || has_screen(ssh).await });
    let mut offer = parse(&text?);
    offer.screen = screen;
    if offer.route == Route::Unknown && is_private(ssh.peer) {
        offer.route = Route::Lan;
    }
    Ok(offer)
}

async fn has_screen(ssh: &Ssh) -> bool {
    let Ok(mut pipe) = ssh.tcp(5900).await else {
        return false;
    };
    let mut hello = [0; 4];
    let read = pipe.read_exact(&mut hello);
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(3), read).await,
        Ok(Ok(_)) if &hello == b"RFB "
    )
}

fn parse(text: &str) -> Offer {
    let mut offer = Offer::default();
    let (mut program, mut socket) = (None, None);
    for (key, value) in text.lines().filter_map(|line| line.split_once('\t')) {
        let value = value.to_owned();
        match key {
            "os" => offer.os = value,
            "home" => offer.home = value,
            "host" => offer.hostname = value,
            "rex" => program = Some(value),
            "rexsock" => socket = Some(value),
            "tmux" => offer.tmux = Some(value),
            "herdr" => offer.herdr = Some(value),
            "mosh" => offer.mosh = Some(value),
            "peer" => offer.route = tailscale_route(&value),
            _ => {}
        }
    }
    offer.rex = socket.map(|socket| RexAt { program, socket });
    offer
}

/// Reads this phone's line of `tailscale status`.
fn tailscale_route(line: &str) -> Route {
    if line.contains("direct ") {
        Route::Direct
    } else if line.contains("relay ") {
        Route::Relay
    } else {
        Route::Unknown
    }
}

fn is_private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        std::net::IpAddr::V6(ip) => {
            ip.is_unicast_link_local() || ip.is_loopback() || (ip.segments()[0] & 0xfe00) == 0xfc00
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_answer() {
        let offer = parse(
            "Welcome to the machine\nos\tDarwin\nhome\t/Users/ann\nhost\tStudio\nrex\t/a b/rex\n\
             rexsock\t/Users/ann/Library/Application Support/rex/server.sock\ntmux\t/opt/homebrew/bin/tmux\n\
             peer\t100.1.2.3 phone ann@ iOS active; relay \"tok\", tx 1 rx 2\n",
        );
        assert_eq!(offer.hostname, "Studio");
        assert_eq!(offer.rex.unwrap().program.as_deref(), Some("/a b/rex"));
        assert_eq!(offer.tmux.as_deref(), Some("/opt/homebrew/bin/tmux"));
        assert_eq!(offer.herdr, None);
        assert_eq!(offer.route, Route::Relay);
    }

    /// What the script finds, for a `PATH` with only these programs.
    fn finds(programs: &[&str], open: bool) -> Offer {
        use std::{fs, os::unix::fs::PermissionsExt, process::Command};
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("comet-probe-{}-{n}", std::process::id()));
        let put = |name: &str, says: &str| {
            fs::write(folder.join(name), format!("#!/bin/sh\n{says}\n")).unwrap();
            fs::set_permissions(folder.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        };
        fs::create_dir_all(&folder).unwrap();
        programs.iter().for_each(|name| put(name, "exit 0"));
        put("spare", if open { "exit 0" } else { "exit 1" });
        let mut script = Command::new("/bin/sh");
        script.args(["-c", SCRIPT]).env_clear().env("HOME", &folder).env("COMET_TMUX", folder.join("spare"));
        let out = script.env("PATH", format!("{}:/usr/bin:/bin", folder.display())).output().unwrap();
        fs::remove_dir_all(folder).unwrap();
        parse(&String::from_utf8(out.stdout).unwrap())
    }

    #[test]
    fn the_tmux_that_comes_along_stands_back() {
        let tmux = |programs: &[&str], open| finds(programs, open).tmux.map(|at| at.rsplit('/').next().unwrap().to_owned());
        assert_eq!(tmux(&[], false).as_deref(), Some("spare"), "there is nothing else");
        assert_eq!(tmux(&["tmux"], true).as_deref(), Some("tmux"), "it opens the same sessions");
        assert_eq!(tmux(&["herdr"], false), None);
        assert_eq!(tmux(&["herdr"], true).as_deref(), Some("spare"), "something is still open there");
    }

    #[test]
    fn a_program_without_a_running_server_is_no_offer() {
        assert_eq!(parse("rex\t/usr/bin/rex\n").rex, None);
    }
}
