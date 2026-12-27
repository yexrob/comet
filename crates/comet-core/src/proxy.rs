//! Shows a site that runs on the computer to a web view on this phone, the
//! way the proxy of a development server does. The phone uses a port of its
//! own, and the site is told the address it has on the computer: many answer
//! nothing else, so that no other site can pass for them.
//!
//! Only the page's own address is changed. What another site asks keeps its
//! name, for the site to refuse.

use std::{
    pin::Pin,
    sync::{Arc, Mutex},
};

use http_body_util::{BodyExt, Either, Full, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Version,
    body::{Bytes, Incoming},
    client::conn::http1::{SendRequest, handshake},
    header::{self, HeaderName, HeaderValue},
    server::conn::http1,
    service::service_fn,
    upgrade,
};
use hyper_util::rt::TokioIo;
use tokio::{net::TcpListener, task::JoinSet};

use crate::{Fault, Result, host::Forward, ssh::BoxPipe};

type Body = Either<Incoming, Full<Bytes>>;
/// Opens one more connection to the site.
pub(crate) type Dial = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<BoxPipe>> + Send>> + Send + Sync>;

/// A page that says no in more than this is passed on as it is.
const LONGEST_NO: usize = 1 << 20;

struct Site {
    /// What the web view calls it, and what it is called on the computer.
    here: String,
    there: String,
    /// What to say when it refuses without a word.
    refused: String,
    dial: Dial,
    /// The connections to it, and the sockets a page keeps open. They end
    /// with the page.
    open: Mutex<JoinSet<()>>,
}

pub(crate) async fn proxy(port: u16, refused: String, dial: Dial) -> Result<Forward> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let near = listener.local_addr()?.port();
    let there = if port == 80 { "localhost".into() } else { format!("localhost:{port}") };
    let site = Arc::new(Site { here: format!("localhost:{near}"), there, refused, dial, open: Mutex::default() });
    let task = tokio::spawn(async move {
        let mut open = JoinSet::new();
        while let Ok((near, _)) = listener.accept().await {
            while open.try_join_next().is_some() {}
            let _ = near.set_nodelay(true);
            let site = site.clone();
            open.spawn(async move {
                // One after the other on a connection, so one there is enough.
                let far = Arc::new(tokio::sync::Mutex::new(None));
                let answer = service_fn(move |asked| {
                    let (site, far) = (site.clone(), far.clone());
                    async move { site.answer(asked, &mut *far.lock().await).await }
                });
                if let Err(fault) = http1::Builder::new().serve_connection(TokioIo::new(near), answer).with_upgrades().await {
                    log::debug!("proxy: {fault}");
                }
            });
        }
    });
    Ok(Forward { port: near, task: task.abort_handle() })
}

impl Site {
    /// A fault closes the connection, as if the site had: the web view knows
    /// what to do with that.
    async fn answer(&self, mut asked: Request<Incoming>, far: &mut Option<SendRequest<Incoming>>) -> Result<Response<Body>> {
        // Another site can have its name lead here.
        if asked.headers().get(header::HOST).is_none_or(|host| host != self.here.as_str()) {
            return Ok(plain(StatusCode::FORBIDDEN, String::new()));
        }
        let is_page = asked.method() == Method::GET
            && asked.headers().get(header::ACCEPT).and_then(|a| a.to_str().ok()).is_some_and(|a| a.contains("text/html"));
        let switches = asked.headers().contains_key(header::UPGRADE);
        let near = switches.then(|| upgrade::on(&mut asked));
        *asked.version_mut() = Version::HTTP_11;
        let headers = asked.headers_mut();
        if !switches {
            drop_hops(headers);
        }
        headers.insert(header::HOST, HeaderValue::from_str(&self.there).map_err(|_| Fault::Lost)?);
        for name in [header::ORIGIN, header::REFERER] {
            self.rename(headers, &name, &[&self.here], &self.there);
        }

        let mut said = self.send(asked, far).await?;
        let status = said.status();
        *said.version_mut() = Version::HTTP_11;
        let bare = self.there.trim_start_matches("localhost");
        let names = [self.there.clone(), format!("127.0.0.1{bare}"), format!("[::1]{bare}")];
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for name in [header::LOCATION, header::ACCESS_CONTROL_ALLOW_ORIGIN] {
            self.rename(said.headers_mut(), &name, &names, &self.here);
        }

        if status == StatusCode::SWITCHING_PROTOCOLS {
            let (Some(near), there) = (near, upgrade::on(&mut said)) else { return Err(Fault::Lost) };
            self.spawn(async move {
                if let (Ok(near), Ok(there)) = tokio::join!(near, there) {
                    let _ = tokio::io::copy_bidirectional(&mut TokioIo::new(near), &mut TokioIo::new(there)).await;
                }
            });
            return Ok(said.map(Either::Left));
        }
        drop_hops(said.headers_mut());
        let long = said.headers().get(header::CONTENT_LENGTH).and_then(|l| l.to_str().ok()?.parse::<usize>().ok());
        if !is_page || !(status.is_client_error() || status.is_server_error()) || long.is_some_and(|l| l > LONGEST_NO) {
            return Ok(said.map(Either::Left));
        }
        let (head, body) = said.into_parts();
        let words = Limited::new(body, LONGEST_NO).collect().await.map_err(|_| Fault::Lost)?.to_bytes();
        if words.trim_ascii().is_empty() {
            return Ok(plain(status, self.page(status)));
        }
        Ok(Response::from_parts(head, Either::Right(Full::new(words))))
    }

    async fn send(&self, mut asked: Request<Incoming>, far: &mut Option<SendRequest<Incoming>>) -> Result<Response<Incoming>> {
        loop {
            let mut kept = far.take();
            if let Some(sender) = &mut kept
                && sender.ready().await.is_err()
            {
                kept = None;
            }
            let (mut sender, kept) = match kept {
                Some(sender) => (sender, true),
                None => (self.connect().await?, false),
            };
            match sender.try_send_request(asked).await {
                Ok(said) => {
                    *far = Some(sender);
                    return Ok(said);
                }
                Err(mut fault) => match fault.take_message() {
                    // It had closed the one that was kept, and got nothing.
                    Some(again) if kept => asked = again,
                    _ => return Err(Fault::Remote(fault.into_error().to_string())),
                },
            }
        }
    }

    async fn connect(&self) -> Result<SendRequest<Incoming>> {
        let pipe = (self.dial)().await?;
        let (sender, connection) = handshake(TokioIo::new(pipe)).await.map_err(|e| Fault::Remote(e.to_string()))?;
        self.spawn(async move {
            let _ = connection.with_upgrades().await;
        });
        Ok(sender)
    }

    fn spawn(&self, work: impl Future<Output = ()> + Send + 'static) {
        let mut open = self.open.lock().unwrap();
        while open.try_join_next().is_some() {}
        open.spawn(work);
    }

    /// Gives an address in a header its other name, if it is one of `from`.
    fn rename(&self, headers: &mut HeaderMap, name: &HeaderName, from: &[&str], to: &str) {
        let Some(value) = headers.get(name).and_then(|v| v.to_str().ok()) else { return };
        let Some(rest) = value.strip_prefix("http://") else { return };
        let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        if from.contains(&&rest[..cut])
            && let Ok(value) = HeaderValue::from_str(&format!("http://{to}{}", &rest[cut..]))
        {
            headers.insert(name, value);
        }
    }

    fn page(&self, status: StatusCode) -> String {
        format!(
            "<!DOCTYPE html><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
             <meta name=color-scheme content=\"light dark\"><style>body{{font:17px -apple-system;text-align:center;\
             margin:35vh 32px 0}}p{{font-size:14px;opacity:.6}}</style>{}<p>{} · {}</p>",
            self.refused,
            self.there,
            status.as_u16(),
        )
    }
}

/// These are about one connection, and here there are two.
fn drop_hops(headers: &mut HeaderMap) {
    for name in ["connection", "keep-alive", "proxy-connection", "transfer-encoding", "te", "trailer", "upgrade"] {
        headers.remove(name);
    }
}

fn plain(status: StatusCode, page: String) -> Response<Body> {
    let mut response = Response::new(Either::Right(Full::new(page.into())));
    *response.status_mut() = status;
    response.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    response
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    use super::*;

    /// A site that takes `answers` one by one, one connection each, and tells
    /// what it was asked. `{port}` in an answer is its own.
    async fn site(answers: Vec<&'static str>) -> (Forward, u16, tokio::sync::mpsc::UnboundedReceiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tell, told) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            for answer in answers {
                let (mut pipe, _) = listener.accept().await.unwrap();
                let _ = tell.send(head(&mut pipe).await);
                pipe.write_all(answer.replace("{port}", &port.to_string()).as_bytes()).await.unwrap();
                if answer.starts_with("HTTP/1.1 101") {
                    let mut said = [0; 4];
                    pipe.read_exact(&mut said).await.unwrap();
                    pipe.write_all(&said).await.unwrap();
                }
            }
        });
        let dial: Dial =
            Arc::new(move || Box::pin(async move { Ok(Box::new(TcpStream::connect(("127.0.0.1", port)).await?) as BoxPipe) }));
        (proxy(port, "Refused".into(), dial).await.unwrap(), port, told)
    }

    async fn head(pipe: &mut TcpStream) -> String {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(pipe.read_u8().await.unwrap());
        }
        String::from_utf8(head).unwrap().to_lowercase()
    }

    async fn ask(near: u16, more: &str) -> TcpStream {
        let mut pipe = TcpStream::connect(("127.0.0.1", near)).await.unwrap();
        pipe.write_all(format!("GET / HTTP/1.1\r\nHost: localhost:{near}\r\n{more}\r\n").as_bytes()).await.unwrap();
        pipe
    }

    async fn all(mut pipe: TcpStream) -> String {
        let mut all = String::new();
        pipe.read_to_string(&mut all).await.unwrap();
        all
    }

    #[tokio::test]
    async fn the_site_hears_its_own_name() {
        let moved = "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{port}/in?a=1\r\nContent-Length: 0\r\n\r\n";
        let (forward, port, mut told) = site(vec![moved, moved]).await;
        let near = forward.port;
        let own = format!("Origin: http://localhost:{near}\r\nReferer: http://localhost:{near}/a\r\nConnection: close\r\n");
        let said = all(ask(near, &own).await).await;
        assert!(said.contains(&format!("location: http://localhost:{near}/in?a=1\r\n")), "{said}");
        let asked = told.recv().await.unwrap();
        for line in ["host: localhost:", "origin: http://localhost:"] {
            assert!(asked.contains(&format!("{line}{port}\r\n")), "{asked}");
        }
        assert!(asked.contains(&format!("referer: http://localhost:{port}/a\r\n")), "{asked}");
        // Another site stays another site, also one whose name only starts alike.
        let other = format!("Origin: http://localhost:{near}.evil.example\r\nConnection: close\r\n");
        all(ask(near, &other).await).await;
        assert!(told.recv().await.unwrap().contains(&format!("origin: http://localhost:{near}.evil.example\r\n")));
    }

    #[tokio::test]
    async fn another_name_that_leads_here_gets_nothing() {
        let (forward, ..) = site(vec![]).await;
        let mut pipe = TcpStream::connect(("127.0.0.1", forward.port)).await.unwrap();
        pipe.write_all(b"GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n").await.unwrap();
        assert!(all(pipe).await.starts_with("HTTP/1.1 403"));
    }

    #[tokio::test]
    async fn a_refusal_without_a_word_gets_one() {
        let bare = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n";
        let (forward, ..) = site(vec![bare, bare, "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnone"]).await;
        let page = "Accept: text/html\r\nConnection: close\r\n";
        let said = all(ask(forward.port, page).await).await;
        assert!(said.starts_with("HTTP/1.1 403") && said.contains("Refused"), "{said}");
        // A script that asks is told what the site said, and no more.
        assert!(!all(ask(forward.port, "Connection: close\r\n").await).await.contains("Refused"));
        assert!(all(ask(forward.port, page).await).await.ends_with("\r\n\r\nnone"));
    }

    #[tokio::test]
    async fn a_connection_the_site_closed_is_opened_again() {
        let (forward, _, mut told) = site(vec!["HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi"; 2]).await;
        let mut pipe = ask(forward.port, "").await;
        let mut two = [0; 2];
        for _ in 0..2 {
            head(&mut pipe).await;
            pipe.read_exact(&mut two).await.unwrap();
            assert_eq!(&two, b"hi");
            told.recv().await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            pipe.write_all(format!("GET / HTTP/1.1\r\nHost: localhost:{}\r\n\r\n", forward.port).as_bytes()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_socket_goes_through_and_ends_with_the_page() {
        let (forward, port, mut told) =
            site(vec!["HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n"]).await;
        let near = forward.port;
        let more = format!("Connection: Upgrade\r\nUpgrade: websocket\r\nOrigin: http://localhost:{near}\r\n");
        let mut pipe = ask(near, &more).await;
        assert!(head(&mut pipe).await.starts_with("http/1.1 101"));
        let asked = told.recv().await.unwrap();
        assert!(asked.contains("upgrade: websocket") && asked.contains(&format!("origin: http://localhost:{port}\r\n")));
        pipe.write_all(b"ping").await.unwrap();
        let mut back = [0; 4];
        pipe.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"ping");
        drop(forward);
        assert_eq!(pipe.read(&mut back).await.unwrap_or(0), 0);
    }
}
