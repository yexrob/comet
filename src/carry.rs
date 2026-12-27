//! Pictures and files on their way to the computer, picked or pasted, to go
//! with a message.

use std::{path::PathBuf, rc::Rc, time::Duration};

use comet_core::chat::Pic;
use nsh_core::{
    access::file_url_path,
    picker::{PickedFile, PickedStatus},
    prelude::*,
};

use crate::{
    photo::{self, Sent},
    store::{self, network},
    words::t,
};

/// The largest file that is sent to the computer.
pub const LARGEST: u64 = 20 << 20;
/// The largest that is read: a photo is made smaller before it goes.
pub const READ: u64 = 80 << 20;
/// A picture above this is made smaller.
const HEAVY: usize = 4 << 20;
/// So many go at once.
pub const MOST: usize = 6;

/// One that is not on the computer yet.
#[derive(Clone, PartialEq)]
pub struct Going {
    /// Those pasted later have a higher one.
    pub id: u64,
    pub file: PickedFile,
    /// Of a picture.
    pub data: Option<SharedString>,
    /// It did not get there, and waits to be sent again.
    pub failed: bool,
}

/// Takes files to the computer. They go to a folder of their own there; the
/// line then names them, which every agent understands.
#[derive(Clone)]
pub struct Carry {
    pub draft: Signal<String>,
    /// Where they go, when not into the text.
    pub sent: Option<Signal<Vec<Sent>>>,
    pub going: Signal<Vec<Going>>,
    pub computer: Rc<dyn Fn() -> Option<String>>,
    pub after: Rc<dyn Fn()>,
}

impl Carry {
    /// Whether some are on their way right now.
    pub fn is_going(&self) -> bool {
        self.going.with(|all| all.iter().any(|g| !g.failed))
    }

    pub fn put(&self, picked: impl Future<Output = Vec<PickedFile>> + 'static) {
        let carry = self.clone();
        store::owned(async move {
            let picked = picked.await;
            let mut files = Vec::new();
            for file in picked {
                let file = match file.status {
                    PickedStatus::Read => network(async move { lighter(file) }).await,
                    _ => Some(file),
                };
                match file {
                    Some(file) if file.status == PickedStatus::Read && file.data.len() as u64 <= LARGEST => files.push(file),
                    _ => store::notice(t!("carry.too_large")),
                }
            }
            if files.is_empty() || carry.is_gone() {
                return;
            }
            let ids: Vec<u64> = files.iter().map(|_| next()).collect();
            carry.going.update(|all| {
                all.extend(ids.iter().zip(files).map(|(id, file)| {
                    let data = photo::is_picture(&file.name, &file.mime).then(|| photo::address(&file.data));
                    Going { id: *id, file, data, failed: false }
                }));
            });
            for id in ids {
                carry.take(id).await;
            }
            if !carry.is_gone() {
                (carry.after)();
            }
        });
    }

    /// Sends one again that did not get there.
    pub fn again(&self, id: u64) {
        self.going.update(|all| all.iter_mut().filter(|g| g.id == id).for_each(|g| g.failed = false));
        let carry = self.clone();
        store::owned(async move { carry.take(id).await });
    }

    /// The page it was for was left.
    fn is_gone(&self) -> bool {
        self.going.try_get().is_none()
    }

    /// As long as it is wanted: it may be taken away meanwhile.
    fn wanted(&self, id: u64) -> Option<Going> {
        self.going.try_get()?.into_iter().find(|g| g.id == id)
    }

    async fn take(&self, id: u64) {
        // Shows one on its way, or one that fails, in tests.
        #[cfg(debug_assertions)]
        if let Some(wait) = std::env::var("COMET_DEMO_PUT").ok().and_then(|w| w.parse().ok()) {
            timer(Duration::from_millis(wait)).await;
        }
        let Some(Going { file, data, .. }) = self.wanted(id) else { return };
        let on = (self.computer)().unwrap_or_default();
        // The first time, in tests.
        #[cfg(debug_assertions)]
        let is_lost = file.name == "lost.png" && std::env::var_os("COMET_DEMO_PUT").is_some() && {
            thread_local!(static WAS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
            !WAS.replace(true)
        };
        #[cfg(not(debug_assertions))]
        let is_lost = false;
        let put = match store::host(&on).filter(|_| !is_lost) {
            Some(host) => {
                let (name, bytes) = (file.name.clone(), file.data.clone());
                network(async move { host.put_file(&name, &bytes).await }).await.and_then(Result::ok)
            }
            None => None,
        };
        if self.wanted(id).is_none() {
            return;
        }
        match (put, self.sent) {
            (Some(path), Some(sent)) => {
                if let Some(data) = &data {
                    photo::keep(&on, Pic::File(path.clone()), data.clone());
                }
                sent.update(|all| {
                    all.push(Sent { id, path, name: file.name, size: file.data.len(), data });
                    all.sort_by_key(|s| s.id);
                });
            }
            (Some(path), None) => self.draft.update(|d| {
                if !d.is_empty() && !d.ends_with(char::is_whitespace) {
                    d.push(' ');
                }
                d.push_str(&path);
                d.push(' ');
            }),
            // It stays, to be sent again.
            (None, Some(_)) => {
                store::notice(t!("carry.failed"));
                return self.going.update(|all| all.iter_mut().filter(|g| g.id == id).for_each(|g| g.failed = true));
            }
            (None, None) => store::notice(t!("carry.failed.later")),
        }
        self.going.update(|all| all.retain(|g| g.id != id));
    }

    /// What was pasted into `field`: files go along, words go in.
    pub fn paste(&self, field: &ElementRef, pasted: &PasteEvent) {
        if !brings_files(pasted) {
            if !pasted.text.is_empty() {
                // Nothing goes in while something is being composed.
                field.commit_composition();
                field.insert_text(pasted.text.clone());
            }
            return;
        }
        let mut files: Vec<PickedFile> = pasted.files.iter().map(|f| PickedFile::new(f.name.clone(), f.mime.clone(), f.data.clone().into())).collect();
        files.extend(pasted.too_large.iter().map(|f| PickedFile::too_large(f.name.clone(), f.mime.clone(), f.len)));
        let mut paths: Vec<PathBuf> = pasted.uris.iter().filter_map(|uri| file_url_path(uri)).collect();
        if files.len() + paths.len() > MOST {
            store::notice(t!("carry.most", n = MOST));
            files.truncate(MOST);
            paths.truncate(MOST - files.len());
        }
        self.put(async move {
            if !paths.is_empty() {
                let count = paths.len();
                let read = network(async move { paths.iter().filter_map(read).collect::<Vec<_>>() }).await.unwrap_or_default();
                if read.len() < count {
                    // Said after what else there is to say.
                    timer(Duration::from_millis(50)).await;
                    store::notice(t!("carry.left_out"));
                }
                files.extend(read);
            }
            files
        });
    }
}

fn next() -> u64 {
    thread_local!(static LAST: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });
    LAST.with(|last| {
        last.set(last.get() + 1);
        last.get()
    })
}

/// A file copied where files are kept. Not a folder.
fn read(path: &PathBuf) -> Option<PickedFile> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let about = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    let most = if photo::is_picture(&name, "") { READ } else { LARGEST };
    if about.len() > most {
        return Some(PickedFile::too_large(name, "", about.len()));
    }
    Some(PickedFile::new(name, "", std::fs::read(path).ok()?.into()))
}

/// A photo is as large as an agent looks at it, in a format they all read.
fn lighter(file: PickedFile) -> PickedFile {
    if !photo::is_picture(&file.name, &file.mime) {
        return file;
    }
    let is_known = photo::format_of(&file.data).is_some_and(|f| f != "heic");
    let is_vector = file.name.to_ascii_lowercase().ends_with(".svg");
    if is_vector || (is_known && file.data.len() <= HEAVY) {
        return file;
    }
    match photo::smaller(&file.data, 2048) {
        Some(bytes) => {
            let stem = file.name.rsplit_once('.').map_or(&*file.name, |(stem, _)| stem);
            PickedFile::new(format!("{stem}.jpg"), "image/jpeg", bytes.into())
        }
        None => file,
    }
}

/// Whether files were copied rather than words. Cells of a table are both,
/// words and a picture of them: those are words. A picture of a web page
/// may come with its address, and a file with its name.
fn brings_files(pasted: &PasteEvent) -> bool {
    if !pasted.uris.is_empty() {
        return true;
    }
    let mut files = pasted.files.iter().chain(&pasted.too_large).peekable();
    if files.peek().is_none() {
        return false;
    }
    let words = pasted.text.trim();
    let is_address = ["http://", "https://", "data:", "file:"].iter().any(|s| words.starts_with(s)) && !words.contains(char::is_whitespace);
    let is_cells = pasted.html.contains("<table");
    words.is_empty() || (is_address && !is_cells) || files.any(|f| f.name == words)
}

#[cfg(test)]
mod tests {
    use nsh_core::{PasteEvent, PastedFile};

    use super::{brings_files, lighter};
    use crate::photo;

    #[test]
    fn a_heavy_photo_is_made_smaller() {
        // Two that nothing compresses: one large, one in a format no agent reads.
        let (w, h) = (3000_u32, 1500_u32);
        let mut seed = 7_u32;
        let mut bmp = Vec::from(*b"BM");
        for n in [54 + w * h * 3, 0, 54, 40, w, h, 1 | 24 << 16, 0, w * h * 3, 2835, 2835, 0, 0] {
            bmp.extend(n.to_le_bytes());
        }
        bmp.extend((0..w * h * 3).map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        }));
        let was = bmp.len();
        let file = lighter(nsh_core::picker::PickedFile::new("照片.bmp", "image/bmp", bmp.into()));
        assert_eq!((&*file.name, &*file.mime, photo::format_of(&file.data)), ("照片.jpg", "image/jpeg", Some("jpeg")));
        assert_eq!((file.size.width.0, file.size.height.0), (2048, 1024));
        assert!(file.data.len() < was);
        let words = nsh_core::picker::PickedFile::new("a.txt", "text/plain", vec![0; 5 << 20].into());
        assert_eq!(lighter(words.clone()), words);
    }

    #[test]
    fn words_are_not_taken_for_files() {
        let with = |text: &str, files: &[&str]| {
            let mut pasted = PasteEvent::new(text);
            pasted.files = files.iter().map(|n| PastedFile::new(*n, "image/png", vec![1])).collect();
            pasted
        };
        assert!(!brings_files(&with("改一下", &[])));
        assert!(!brings_files(&with("https://a.b/c.png", &[])));
        // Cells of a table.
        assert!(!brings_files(&with("1\t2\n3\t4", &["image.png"])));
        assert!(brings_files(&with("", &["image.png"])));
        assert!(brings_files(&with("https://a.b/c.png", &["image.png"])));
        // The same in a cell.
        let mut cell = with("https://a.b/c.png", &["image.png"]);
        cell.html = "<table><tr><td>https://a.b/c.png</td></tr></table>".into();
        assert!(!brings_files(&cell));
        assert!(brings_files(&with("截图.png", &["截图.png"])));
        assert!(!brings_files(&with("https://a.b/c.png 看这个", &["image.png"])));
        let mut found = with("报价单.pdf", &[]);
        found.uris = vec!["file:///w/%E6%8A%A5.pdf".into()];
        assert!(brings_files(&found));
        let mut large = with("", &[]);
        large.too_large = vec![PastedFile::too_large("a.png", "image/png", 1 << 30)];
        assert!(brings_files(&large));
    }
}
