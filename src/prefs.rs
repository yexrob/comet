//! What the person chose about the app itself.

use std::collections::{BTreeMap, BTreeSet};

use comet_core::{PaneRef, Source};
use nsh_core::{element::Appearance, platform::Locale, prelude::*};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Look {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Language {
    /// The device's.
    #[default]
    Auto,
    Chinese,
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Cursor {
    /// As the program asks for it.
    #[default]
    Program,
    Block,
    Bar,
    Underline,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub look: Look,
    pub language: Language,
    /// The terminal's colors.
    pub theme: Look,
    /// The row of keys over the keyboard.
    pub keys: bool,
    /// Keys left out of that row, by what they show.
    pub without: BTreeSet<String>,
    /// How long the stick is held before it repeats, and then how often: up
    /// and down, and sideways. In hundredths of a second.
    pub wait: u32,
    pub steps: u32,
    pub slides: u32,
    /// A terminal that had the keyboard has it again.
    pub keeps: bool,
    /// Tells when an agent waits for an answer, and when one is done.
    pub asks: bool,
    pub done: bool,
    /// Asks before it opens a page from elsewhere.
    pub wary: bool,
    /// How a picture or a page opens.
    pub opens: crate::store::How,
    /// Opens only for its owner.
    pub locked: bool,
    pub haptic: bool,
    /// The cursor glides to its next place.
    pub glide: bool,
    /// Nothing is shown of it while other apps are.
    pub cover: bool,
    /// Opens where it was left.
    pub resume: bool,
    /// On the tailnet by itself.
    pub tailnet: bool,
    /// The tab that was open last: its computer, and the pane.
    pub last: Option<(String, PaneRef)>,
    /// The terminal's text, in points.
    pub font: f32,
    /// Menlo rather than JetBrains Mono.
    pub menlo: bool,
    /// How much higher a line is, in hundredths.
    pub spacing: u32,
    pub contrast: bool,
    pub cursor: Cursor,
    pub blinks: bool,
    /// Sections of the list that are folded.
    pub shut: BTreeSet<String>,
    /// Tabs whose agent is done and was looked at since, and which report
    /// of it that was.
    pub seen: BTreeMap<String, String>,
    /// The list at the side of a wide window is put away.
    pub alone: bool,
    /// The computer whose page is in front.
    pub page: Option<String>,
    /// When each computer was last connected, in seconds since 1970.
    pub met: BTreeMap<String, u64>,
    /// Only sessions of this one are listed.
    pub only: Option<Source>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { look: Look::Auto, language: Language::Auto, theme: Look::Auto, keys: true, without: BTreeSet::new(), wait: 30, steps: 19, slides: 12, keeps: false, asks: true, done: true, wary: true, opens: Default::default(), locked: false, haptic: true, glide: true, cover: true, resume: true, tailnet: false, last: None, font: 12.0, menlo: false, spacing: 0, contrast: true, cursor: Cursor::Program, blinks: false, shut: BTreeSet::new(), seen: BTreeMap::new(), met: BTreeMap::new(), page: None, alone: false, only: None }
    }
}

/// Seconds since 1970.
pub fn clock() -> u64 {
    std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs()
}

pub fn now() -> Prefs {
    global::<Prefs>().get_untracked()
}

pub fn with_now<T>(f: impl FnOnce(&Prefs) -> T) -> T {
    global::<Prefs>().with_untracked(f)
}

impl Prefs {
    /// How a terminal draws its text.
    pub fn style(&self) -> comet_term::Style {
        use comet_term::Shape;
        comet_term::Style {
            menlo: self.menlo,
            spacing: self.spacing as f32 / 100.0,
            contrast: self.contrast,
            cursor: match self.cursor {
                Cursor::Program => None,
                Cursor::Block => Some(Shape::Block),
                Cursor::Bar => Some(Shape::Bar),
                Cursor::Underline => Some(Shape::Underline),
            },
        }
    }
}

/// Follows what `f` reads.
pub fn with<T>(f: impl FnOnce(&Prefs) -> T) -> T {
    global::<Prefs>().with(f)
}

fn file() -> Option<std::path::PathBuf> {
    nsh_core::data_dir().map(|dir| dir.join("prefs.json"))
}

pub fn change(f: impl FnOnce(&mut Prefs)) {
    let prefs = global::<Prefs>();
    prefs.update(f);
    let new = prefs.get_untracked();
    let Some(file) = file() else { return };
    let written = std::fs::create_dir_all(file.parent().expect("a file is in a folder"))
        .and_then(|()| std::fs::write(&file, serde_json::to_vec(&new).unwrap_or_default()));
    if let Err(error) = written {
        log::error!("preferences were not saved: {error}");
    }
}

pub fn load() {
    let saved = file().and_then(|file| std::fs::read(file).ok()).and_then(|t| serde_json::from_slice::<Prefs>(&t).ok());
    if let Some(saved) = saved {
        global::<Prefs>().set(saved);
    }
}

/// Dresses the app as chosen. A terminal in front brings its own colors, and
/// the glass over it goes with them.
pub fn follow() {
    let worn = stored(Look::Auto);
    effect(move || {
        let terminal = crate::store::routes().iter().any(|(_, r)| matches!(r, crate::store::Route::Pane { .. }));
        let look = with(|p| if terminal && p.theme != Look::Auto { p.theme } else { p.look });
        if worn.with(|w| std::mem::replace(w, look)) != look {
            dress(look);
        }
    });
}

/// Speaks the language chosen, in all windows.
pub fn speak() {
    let spoken = stored(Language::Auto);
    effect(move || {
        let language = with(|p| p.language);
        if spoken.with(|s| std::mem::replace(s, language)) != language {
            set_locale(match language {
                Language::Auto => None,
                Language::Chinese => Locale::parse("zh-Hans"),
                Language::English => Locale::parse("en"),
            });
        }
    });
}

fn dress(look: Look) {
    set_color_scheme(match look {
        Look::Auto => Appearance::default(),
        Look::Light => Appearance::Light,
        Look::Dark => Appearance::Dark,
    });
}
