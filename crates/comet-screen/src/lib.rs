//! The screen of a computer: [`Glass`] says what part of it shows and where
//! the pointer is, [`render::Painter`] draws it, [`fingers::Fingers`] turns
//! touches into what a mouse does, and `hand` says whether that goes out.

pub mod drafts;
#[cfg(test)]
mod drawn;
pub mod film;
pub mod fingers;
mod hand;
mod looks;
pub mod nebula;
mod plane;
pub mod render;
pub mod room;
pub mod scroll;
mod still;

use std::sync::{Arc, Mutex};

use comet_core::rfb::Screen;
use film::Film;
use nsh_gpu::GpuWaker;
use room::{Extent, Room};

/// Where the picture lies in the view: its corner, in points, and how many
/// points a pixel of it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

/// Where it is to be.
#[derive(Debug, Clone, Copy)]
enum Aim {
    At(Place),
    /// Fitted, whatever its size becomes.
    In(Room),
}

impl Default for Aim {
    fn default() -> Self {
        Self::At(Place::default())
    }
}

impl Aim {
    fn place(&self, seen: Extent) -> Place {
        match self {
            Self::At(place) => *place,
            Self::In(room) => room.place(seen),
        }
    }
}

/// Where the pictures come from.
#[derive(Clone)]
enum Shown {
    /// Another computer's screen sharing.
    Pixels(Arc<Mutex<Screen>>),
    Film(Arc<Mutex<Film>>),
}

#[derive(Default)]
struct State {
    screen: Option<Shown>,
    to: Aim,
    /// The next frame is there already, with no way in between.
    now: bool,
    pointer: (f32, f32),
    waker: Option<GpuWaker>,
}

/// Shared by the page and the renderer; cheap to clone.
#[derive(Clone, Default)]
pub struct Glass(Arc<Mutex<State>>);

impl Glass {
    pub fn show(&self, screen: Arc<Mutex<Screen>>) {
        self.0.lock().unwrap().screen = Some(Shown::Pixels(screen));
        self.wake();
    }

    pub fn show_film(&self, film: Arc<Mutex<Film>>) {
        self.0.lock().unwrap().screen = Some(Shown::Film(film));
        self.wake();
    }

    fn go(&self, to: Aim, now: bool) {
        let mut state = self.0.lock().unwrap();
        state.to = to;
        state.now |= now;
        drop(state);
        self.wake();
    }

    /// Moves the picture, at once while a finger holds it.
    pub fn aim(&self, to: Place, now: bool) {
        self.go(Aim::At(to), now);
    }

    /// Fits the picture into this room, also when its size changes.
    pub fn fit(&self, room: Room, now: bool) {
        self.go(Aim::In(room), now);
    }

    /// Where it is going.
    pub fn place(&self) -> Place {
        let to = self.0.lock().unwrap().to;
        to.place(self.extent().unwrap_or_default())
    }

    /// The pointer, in the screen's pixels.
    pub fn pointer(&self) -> (f32, f32) {
        self.0.lock().unwrap().pointer
    }

    pub fn point(&self, x: f32, y: f32) {
        self.0.lock().unwrap().pointer = (x, y);
        self.wake();
    }

    /// All there is to see, once that is known: with what sticks out of a
    /// window.
    pub fn extent(&self) -> Option<Extent> {
        let screen = self.0.lock().unwrap().screen.clone()?;
        let extent = match screen {
            Shown::Pixels(screen) => {
                let screen = screen.lock().unwrap();
                Extent { wide: screen.width.into(), high: screen.height.into(), ..Extent::default() }
            }
            Shown::Film(film) => film.lock().unwrap().shot.extent(),
        };
        (extent.wide > 0.0).then_some(extent)
    }

    /// The screen's size in pixels, once it is known, or the window's in
    /// points.
    pub fn size(&self) -> Option<(f32, f32)> {
        let screen = self.0.lock().unwrap().screen.clone()?;
        let (width, height) = match screen {
            Shown::Pixels(screen) => {
                let screen = screen.lock().unwrap();
                (f32::from(screen.width), f32::from(screen.height))
            }
            Shown::Film(film) => {
                let film = film.lock().unwrap();
                (film.shot.width as f32, film.shot.height as f32)
            }
        };
        (width > 0.0).then_some((width, height))
    }

    pub fn wake(&self) {
        let waker = self.0.lock().unwrap().waker.clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}
