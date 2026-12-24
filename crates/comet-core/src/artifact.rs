//! What an agent made that a person may want to look at: files it wrote,
//! pages it serves on the computer, links it names.

/// How a file is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A page: HTML or SVG, or anything reached by an address.
    Page,
    Markdown,
    Image,
    Pdf,
    /// Word, Excel, PowerPoint, Pages, Numbers, Keynote, RTF.
    Document,
    /// CSV and TSV.
    Table,
    Audio,
    Video,
    /// USDZ, which the phone shows in 3D.
    Model,
    Notebook,
    Code,
    /// Offered for saving, not shown.
    Other,
}

impl Kind {
    pub fn of(path: &str) -> Self {
        let name = path.rsplit('/').next().unwrap_or(path);
        let Some((_, extension)) = name.rsplit_once('.') else {
            return match name {
                "Makefile" | "Dockerfile" | "Justfile" | "Gemfile" | "Procfile" => Kind::Code,
                _ => Kind::Other,
            };
        };
        match extension.to_ascii_lowercase().as_str() {
            "html" | "htm" | "xhtml" | "svg" => Kind::Page,
            "md" | "markdown" | "mdx" => Kind::Markdown,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp" | "tif" | "tiff" | "ico" => {
                Kind::Image
            }
            "pdf" => Kind::Pdf,
            "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pages" | "numbers" | "key" | "rtf" => Kind::Document,
            "csv" | "tsv" => Kind::Table,
            "mp3" | "m4a" | "wav" | "aac" | "flac" | "aiff" | "caf" => Kind::Audio,
            "mp4" | "mov" | "m4v" => Kind::Video,
            "usdz" | "reality" => Kind::Model,
            "ipynb" => Kind::Notebook,
            "txt" | "log" | "json" | "jsonl" | "yaml" | "yml" | "toml" | "xml" | "ini" | "conf" | "rs" | "go" | "py"
            | "rb" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "vue" | "svelte" | "css" | "scss" | "less" | "c"
            | "h" | "cc" | "cpp" | "hpp" | "m" | "mm" | "swift" | "kt" | "java" | "cs" | "php" | "sh" | "bash"
            | "zsh" | "fish" | "lua" | "sql" | "graphql" | "proto" | "diff" | "patch" | "tex" | "zig" | "dart"
            | "ex" | "exs" | "hs" | "scala" | "r" | "jl" | "tf" | "gradle" => Kind::Code,
            _ => Kind::Other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Place {
    /// An absolute path on the computer.
    File(String),
    /// A server on the computer itself, reached through the connection.
    Port { port: u16, path: String },
    /// Anywhere else.
    Url(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Artifact {
    pub place: Place,
    pub kind: Kind,
}

impl Artifact {
    pub fn file(path: &str, cwd: &str) -> Self {
        Self {
            kind: Kind::of(path),
            place: Place::File(absolute(path, cwd)),
        }
    }

    /// An address, a port, or a path, as a person types it or a terminal
    /// shows it.
    pub fn parse(text: &str, cwd: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() || text.chars().any(char::is_control) {
            return None;
        }
        if let Ok(port @ 1..) = text.trim_start_matches(':').parse::<u16>() {
            return Some(Self::port(port, "/"));
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme @ ("http" | "https"), rest)) => (Some(scheme), rest),
            Some(("file", rest)) => return rest.starts_with('/').then(|| Self::file(&decode(rest), cwd)),
            Some(_) => return None,
            None => (None, text),
        };
        let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (host, path) = rest.split_at(cut);
        let (name, port) = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => (name, port.parse::<u16>().ok()),
            _ => (host, None),
        };
        let own = matches!(name, "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]");
        match (own, scheme, port) {
            // TLS would not match the address the phone uses.
            (true, None | Some("http"), port) if scheme.is_some() || port.is_some() => {
                Some(Self::port(port.unwrap_or(80), path))
            }
            (_, Some(_), _) if !name.is_empty() => Some(Self {
                place: Place::Url(text.to_owned()),
                kind: Kind::Page,
            }),
            (_, None, _) => {
                // `src/main.rs:12:3` names a file too.
                let file = text.trim_end_matches(|c: char| c == ':' || c.is_ascii_digit());
                let file = if text[file.len()..].starts_with(':') { file } else { text };
                (Kind::of(file) != Kind::Other).then(|| Self::file(file, cwd))
            }
            _ => None,
        }
    }

    fn port(port: u16, path: &str) -> Self {
        let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
        Self {
            place: Place::Port { port, path },
            kind: Kind::Page,
        }
    }

    pub fn name(&self) -> String {
        match &self.place {
            Place::File(path) => path.rsplit('/').next().unwrap_or(path).to_owned(),
            Place::Port { port, path } if path == "/" => format!("localhost:{port}"),
            Place::Port { port, path } => format!("localhost:{port}{path}"),
            Place::Url(url) => {
                let bare = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
                bare.trim_end_matches('/').to_owned()
            }
        }
    }
}

fn absolute(path: &str, cwd: &str) -> String {
    if path.starts_with('/') || path.starts_with("~/") {
        return path.to_owned();
    }
    let mut parts: Vec<&str> = cwd.trim_end_matches('/').split('/').collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.len() > 1 => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

pub(crate) fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3).and_then(|h| u8::from_str_radix(h, 16).ok()))
            .flatten();
        out.push(hex.unwrap_or(bytes[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The addresses in a text.
pub fn addresses(text: &str, cwd: &str) -> Vec<Artifact> {
    let mut found = Vec::new();
    for scheme in ["http://", "https://"] {
        for (at, _) in text.match_indices(scheme) {
            let rest = &text[at..];
            // Chinese prose has no space after an address.
            let end = rest
                .find(|c: char| !c.is_ascii() || c.is_ascii_control() || " \"'`<>|\\^{}".contains(c))
                .unwrap_or(rest.len());
            let mut link = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']);
            // `[name](https://…)`: the bracket belongs to the sentence.
            while link.ends_with([')', ']']) && link.matches(['(', '[']).count() < link.matches([')', ']']).count() {
                link = &link[..link.len() - 1];
            }
            found.extend(Artifact::parse(link, cwd).map(|artifact| (at, artifact)));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, artifact)| artifact).collect()
}

/// The names of files in a reply, in `code` or as `[links](path)`. Source
/// files are left out: a reply names many, and they are not what was made.
pub fn files(text: &str) -> Vec<&str> {
    let code = text.split('`').skip(1).step_by(2);
    let links = text.split("](").skip(1).filter_map(|rest| rest.split(')').next());
    code.chain(links)
        .filter(|word| !word.contains("://") && !word.contains(char::is_whitespace) && !word.contains(['*', '<', '{']))
        .filter(|word| {
            Artifact::parse(word, "/").is_some_and(|a| matches!(a.place, Place::File(_)) && a.kind != Kind::Code)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(found: Vec<Artifact>) -> Vec<String> {
        found.iter().map(Artifact::name).collect()
    }

    #[test]
    fn reads_what_a_person_types() {
        let place = |text| Artifact::parse(text, "/w/app").map(|a| a.place);
        let port = |port, path: &str| Some(Place::Port { port, path: path.into() });
        let file = |path: &str| Some(Place::File(path.into()));
        assert_eq!(place("5173"), port(5173, "/"));
        assert_eq!(place("localhost:3000/a?b=1"), port(3000, "/a?b=1"));
        assert_eq!(place("http://0.0.0.0:8080"), port(8080, "/"));
        assert_eq!(place("https://example.com/x"), Some(Place::Url("https://example.com/x".into())));
        assert_eq!(place("docs/../a.md"), file("/w/app/a.md"));
        assert_eq!(place("src/main.rs:12"), file("/w/app/src/main.rs"));
        assert_eq!(place("file:///w/a%20b.html"), file("/w/a b.html"));
        for bad in ["", "0", "99999", "javascript:alert(1)", "ssh://host", "hello", "https://"] {
            assert_eq!(place(bad), None, "{bad}");
        }
    }

    #[test]
    fn finds_addresses_and_files_in_a_reply() {
        let text = "页面在 http://localhost:5173/，说明见[这里](https://a.dev/x_(y))。报告是 `out/report.html`，\
                    改了 `src/main.rs`，图在 [图](shots/a.png)。";
        assert_eq!(names(addresses(text, "/w")), ["localhost:5173", "a.dev/x_(y)"]);
        assert_eq!(files(text), ["out/report.html", "shots/a.png"]);
    }
}
