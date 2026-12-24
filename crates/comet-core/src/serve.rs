//! Serves one file of the computer, and what lies beside it, to a web view on
//! this phone: a page finds its pictures and scripts, a film can be moved
//! about in, and the web view shows what it can (PDF, Office, sound).
//!
//! The page is not trusted, and neither is another app on the phone. An
//! address starts with a random word, and only files that belong to a page
//! are given, from the folder of the first one down: no hidden files, no
//! links that lead elsewhere, no names that say nothing about the content.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::watch,
};

use crate::{
    Fault, Result,
    artifact::{Kind, decode},
    host::{Forward, Link, quote},
    ssh::Ssh,
};

pub(crate) async fn serve(links: watch::Receiver<Option<Link>>, file: &str) -> Result<(Forward, String)> {
    let link = links.borrow().clone().ok_or(Fault::Lost)?;
    let whole = match file.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None => quote(file),
    };
    let there = link.ssh.script(&format!("[ -f {whole} ] && [ -r {whole} ] && echo yes || echo no\n")).await?;
    match there.trim() {
        "yes" => {}
        "no" => return Err(Fault::Remote("the file is not there or cannot be read".into())),
        _ => return Err(Fault::Lost),
    }
    let (folder, name) = file.rsplit_once('/').ok_or(Fault::Remote("not a whole path".into()))?;
    let folder = if folder.is_empty() { "/" } else { folder }.to_owned();
    let mut word = [0; 18];
    getrandom::fill(&mut word).map_err(|_| Fault::Remote("no randomness".into()))?;
    let word = URL_SAFE_NO_PAD.encode(word);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let address = format!("http://localhost:{port}/{word}/{}", encode(name));
    let first = name.to_owned();
    let task = tokio::spawn(async move {
        let mut open = tokio::task::JoinSet::new();
        while let Ok((near, _)) = listener.accept().await {
            while open.try_join_next().is_some() {}
            let Some(link) = links.borrow().clone() else { continue };
            let (folder, word, first) = (folder.clone(), word.clone(), first.clone());
            open.spawn(async move {
                if let Err(fault) = answer(near, &link.ssh, &folder, &word, &first).await {
                    log::debug!("serve: {fault}");
                }
            });
        }
    });
    Ok((Forward { port, task: task.abort_handle() }, address))
}

async fn answer(near: TcpStream, ssh: &Ssh, folder: &str, word: &str, first: &str) -> Result<()> {
    let mut near = BufReader::new(near);
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let more = (&mut near).take(16 << 10).read_until(b'\n', &mut head).await?;
        if more == 0 || head.len() > 16 << 10 {
            return Ok(());
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let Some(asked) = Asked::read(&head, word, first) else {
        return refuse(&mut near, "404 Not Found").await;
    };
    let path = format!("{}/{}", folder.trim_end_matches('/'), asked.file);
    let base = match path.strip_prefix("~/") {
        Some(rest) => format!("\"$HOME\"/{}", quote(rest)),
        None => quote(&path),
    };
    let root = match folder.strip_prefix('~') {
        Some(rest) => format!("\"$HOME\"{}", if rest.is_empty() { String::new() } else { quote(rest) }),
        None => quote(folder),
    };
    let (from, to) = asked.range.unwrap_or((None, None));
    let number = |n: Option<u64>| n.map(|n| n.to_string()).unwrap_or_default();
    // The first file may be a link: the person asked for it by name.
    let link = if asked.file == first { "" } else { "[ -L \"$f\" ] && no\n" };
    let script = format!(
        "no() {{ echo no; exit; }}\nf={base}\nroot=$(cd -P {root} 2>/dev/null && pwd -P) || no\n\
         d=$(cd -P \"${{f%/*}}/\" 2>/dev/null && pwd -P) || no\n\
         case $d/ in \"${{root%/}}\"/*) ;; *) no ;; esac\n{link}[ -f \"$f\" ] && [ -r \"$f\" ] || no\n\
         size=$(wc -c < \"$f\" | tr -d \" \")\na={} b={}\n\
         if [ -z \"$a\" ] && [ -n \"$b\" ]; then a=$((size > b ? size - b : 0)); b=; fi\n\
         a=${{a:-0}}\n[ -n \"$b\" ] && [ \"$b\" -lt \"$size\" ] || b=$((size - 1))\n\
         echo \"ok $size $a $b\"\n[ {} = 1 ] && exit\n\
         [ \"$a\" -le \"$b\" ] && tail -c \"+$((a + 1))\" \"$f\" | head -c \"$((b - a + 1))\"\n",
        number(from),
        number(to),
        u8::from(asked.head_only),
    );
    let mut far = BufReader::new(ssh.spawn(&format!("/bin/sh -c {}", quote(&script))).await?);
    let mut line = String::new();
    far.read_line(&mut line).await?;
    let found: Vec<u64> = line.split(' ').skip(1).filter_map(|n| n.trim().parse().ok()).collect();
    let [size, from, to] = found[..] else {
        return refuse(&mut near, "404 Not Found").await;
    };
    if asked.range.is_some() && from >= size {
        return refuse(&mut near, "416 Range Not Satisfiable").await;
    }
    let length = (to + 1).saturating_sub(from).min(size);
    let (status, part) = match asked.range {
        Some(_) => ("206 Partial Content", format!("Content-Range: bytes {from}-{to}/{size}\r\n")),
        None => ("200 OK", String::new()),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {length}\r\n{part}Accept-Ranges: bytes\r\n{COMMON}",
        mime(&asked.file).unwrap_or("application/octet-stream"),
    );
    near.write_all(head.as_bytes()).await?;
    if !asked.head_only {
        tokio::io::copy(&mut far.take(length), &mut near).await?;
    }
    near.shutdown().await?;
    Ok(())
}

/// The address holds the random word, so no other site may learn it.
const COMMON: &str = "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n\
                      X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";

async fn refuse(near: &mut BufReader<TcpStream>, status: &str) -> Result<()> {
    near.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n{COMMON}").as_bytes()).await?;
    near.shutdown().await?;
    Ok(())
}

#[derive(Debug, PartialEq)]
struct Asked {
    /// Below the folder.
    file: String,
    head_only: bool,
    /// From and to, both included; without the first, the last so many.
    range: Option<(Option<u64>, Option<u64>)>,
}

impl Asked {
    fn read(head: &str, word: &str, first: &str) -> Option<Self> {
        let mut lines = head.split("\r\n");
        let mut request = lines.next()?.split(' ');
        let head_only = match request.next()? {
            "GET" => false,
            "HEAD" => true,
            _ => return None,
        };
        let path = request.next()?.split(['?', '#']).next()?;
        let file = decode(path.strip_prefix('/')?.strip_prefix(word)?.strip_prefix('/')?);
        let plain = file.split('/').all(|part| !part.is_empty() && !part.starts_with('.'));
        let known = file == first || (plain && mime(&file).is_some());
        if !known || file.chars().any(char::is_control) {
            return None;
        }
        let range = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("range"))
            .and_then(|(_, value)| value.trim().strip_prefix("bytes=")?.split_once('-'))
            .and_then(|(from, to)| {
                let number = |n: &str| if n.is_empty() { Some(None) } else { n.parse().ok().map(Some) };
                Some((number(from)?, number(to)?)).filter(|range| *range != (None, None))
            });
        Some(Self { file, head_only, range })
    }
}

/// What a file is, for the kinds a page may use.
fn mime(name: &str) -> Option<&'static str> {
    let extension = name.rsplit('/').next()?.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" => "application/xhtml+xml",
        "svg" => "image/svg+xml",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "wasm" => "application/wasm",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" | "heif" => "image/heic",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "pages" => "application/vnd.apple.pages",
        "numbers" => "application/vnd.apple.numbers",
        "key" => "application/vnd.apple.keynote",
        "rtf" => "text/rtf",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aiff" => "audio/aiff",
        "caf" => "audio/x-caf",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "usdz" => "model/vnd.usdz+zip",
        "glb" => "model/gltf-binary",
        "csv" | "tsv" | "txt" | "md" => "text/plain; charset=utf-8",
        _ => return None,
    })
}

/// Whether a web view shows this kind when it is served.
pub fn is_served(kind: Kind) -> bool {
    matches!(kind, Kind::Page | Kind::Image | Kind::Pdf | Kind::Document | Kind::Audio | Kind::Video)
}

fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(path: &str, more: &str) -> Option<Asked> {
        Asked::read(&format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{more}\r\n"), "w0rd", "报告.html")
    }

    #[test]
    fn gives_only_what_belongs_to_the_page() {
        let file = |path: &str| asked(path, "").map(|a| a.file);
        assert_eq!(file(&format!("/w0rd/{}", encode("报告.html"))).as_deref(), Some("报告.html"));
        assert_eq!(file("/w0rd/img/a.png?v=2").as_deref(), Some("img/a.png"));
        for bad in [
            "/a.png",
            "/other/a.png",
            "/w0rd/../a.png",
            "/w0rd/%2e%2e/a.png",
            "/w0rd/.git/a.json",
            "/w0rd/.env",
            "/w0rd/id_rsa",
            "/w0rd//etc/a.json",
            "/w0rd/server.pem",
            "/w0rd/a%0a.png",
        ] {
            assert_eq!(file(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_ranges() {
        let range = |value: &str| asked("/w0rd/a.mp4", &format!("range: {value}\r\n")).unwrap().range;
        assert_eq!(range("bytes=0-1"), Some((Some(0), Some(1))));
        assert_eq!(range("bytes=5-"), Some((Some(5), None)));
        assert_eq!(range("bytes=-9"), Some((None, Some(9))));
        assert_eq!(range("bytes=-"), None);
        assert_eq!(range("lines=1-2"), None);
    }
}
