//! The screen of a computer: [`Glass`] says what part of it shows and where
//! the pointer is, [`render::Painter`] draws it, [`fingers::Fingers`] turns
//! touches into what a mouse does.

pub mod film;
pub mod fingers;
pub mod nebula;
mod plane;
pub mod render;

use std::sync::{Arc, Mutex};

use comet_core::rfb::Screen;
use film::Film;
use nsh_gpu::GpuWaker;

/// Where the picture lies in the view: its corner, in points, and how many
/// points a pixel of it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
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
    to: Place,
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

    /// Moves the picture, at once while a finger holds it.
    pub fn aim(&self, to: Place, now: bool) {
        let mut state = self.0.lock().unwrap();
        state.to = to;
        state.now |= now;
        drop(state);
        self.wake();
    }

    /// Where it is going.
    pub fn place(&self) -> Place {
        self.0.lock().unwrap().to
    }

    /// The pointer, in the screen's pixels.
    pub fn pointer(&self) -> (f32, f32) {
        self.0.lock().unwrap().pointer
    }

    pub fn point(&self, x: f32, y: f32) {
        self.0.lock().unwrap().pointer = (x, y);
        self.wake();
    }

    /// The screen's size in pixels, once it is known.
    pub fn size(&self) -> Option<(f32, f32)> {
        let screen = self.0.lock().unwrap().screen.clone()?;
        let (width, height) = match screen {
            Shown::Pixels(screen) => {
                let screen = screen.lock().unwrap();
                (f32::from(screen.width), f32::from(screen.height))
            }
            Shown::Film(film) => {
                let film = film.lock().unwrap();
                (film.width as f32, film.height as f32)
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
