//! What the phone looks at, from the wish for it until there is a picture of
//! it. Between the two older pictures still come, and what was seen of it
//! last time shows.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use comet_link::{
    shards::Part,
    wire::{Look, Window},
};

use crate::{
    film::{Film, Picture, Shot},
    still::Still,
};

/// So many are kept as they were seen last.
const KEPT: usize = 6;

#[derive(Default)]
pub struct Looks {
    look: Look,
    /// The computer lets one choose. An older one only shows a display.
    chooses: bool,
    /// How many times this connection was asked for something else, and which
    /// of those was answered.
    asked: u32,
    said: Option<u32>,
    /// The first picture of that, and what it is, until it shows.
    first: u32,
    shape: Option<Shot>,
    /// The last picture there is. A window that nothing happens in sends no
    /// other.
    last: Option<(u32, Picture, Option<Part>)>,
    /// The number of the picture that shows, if it came over this connection.
    pub id: Option<u32>,
    kept: Vec<Shot>,
    windows: Vec<Window>,
    small: HashMap<u32, Vec<u8>>,
}

fn is(shot: &Shot, id: u32) -> bool {
    shot.window.as_ref().is_some_and(|window| window.id == id)
}

impl Looks {
    pub fn new(look: Look) -> Self {
        Self { look, ..Self::default() }
    }

    pub fn look(&self) -> Look {
        self.look
    }

    pub fn is_choosing(&self) -> bool {
        self.look == Look::Choose
    }

    /// What the next picture will be of, once that is known.
    pub fn shape(&self) -> Option<&Shot> {
        self.shape.as_ref()
    }

    /// Another connection begins, with the look that is wanted now.
    pub fn anew(&mut self, chooses: bool) {
        if !chooses {
            self.look = Look::Whole;
        }
        self.chooses = chooses;
        (self.asked, self.said, self.first) = (0, None, 0);
        (self.shape, self.last, self.id) = (None, None, None);
    }

    /// Something else is wanted: which one this is, for the computer.
    pub fn turns(&mut self, look: Look, side: i8, film: &Mutex<Film>) -> u32 {
        self.look = look;
        self.asked += 1;
        (self.said, self.shape, self.id) = (None, None, None);
        let shown = film.lock().unwrap().shot.clone();
        match look {
            Look::Window { id, .. } if !is(&shown, id) => self.swap(self.known(id), side, film),
            Look::Whole if !shown.is_desktop() => {
                let was = self.kept.iter().find(|shot| shot.is_desktop()).cloned();
                self.swap(was.unwrap_or_default(), side, film);
            }
            Look::Phone { size, .. } if !shown.own => {
                let was = self.kept.iter().find(|shot| shot.own).cloned();
                self.swap(was.unwrap_or_else(|| Shot::own(size)), side, film);
            }
            _ => {}
        }
        self.asked
    }

    /// The window as far as it is known: as it was last, or small.
    fn known(&self, id: u32) -> Shot {
        if let Some(shot) = self.kept.iter().find(|shot| is(shot, id)) {
            return shot.clone();
        }
        let Some(window) = self.windows.iter().find(|window| window.id == id) else { return Shot::default() };
        let picture = self.small.get(&id).and_then(|bytes| Still::read(bytes)).map(|still| Picture::Still(Arc::new(still)));
        Shot { picture, ..Shot::of(window.clone(), (window.place.wide, window.place.high)) }
    }

    fn swap(&mut self, to: Shot, side: i8, film: &Mutex<Film>) {
        let mut film = film.lock().unwrap();
        self.kept.retain(|shot| !shot.is_same(&film.shot) && !shot.is_same(&to));
        let was = std::mem::replace(&mut film.shot, to);
        if was.picture.is_some() {
            self.kept.push(was);
        }
        if self.kept.len() > KEPT {
            self.kept.remove(0);
        }
        film.pointer = None;
        (film.side, film.turn, film.count) = (side, film.turn + 1, film.count + 1);
    }

    /// The computer says what the pictures from `first` on are. True if there
    /// is one already, and shows.
    pub fn becomes(&mut self, mut shape: Shot, n: u32, first: u32, film: &Mutex<Film>) -> bool {
        // It did not know yet that something else is wanted.
        if n < self.asked {
            return false;
        }
        shape.own = shape.window.is_none() && matches!(self.look, Look::Phone { .. });
        // An older computer does not say which picture is the first.
        if !self.chooses && self.said.is_some() {
            self.last = None;
        }
        (self.said, self.first, self.shape) = (Some(n), first, Some(shape));
        self.shows(film)
    }

    /// A picture is there. True if it shows.
    pub fn has(&mut self, id: u32, picture: Picture, part: Option<Part>, film: &Mutex<Film>) -> bool {
        self.last = Some((id, picture, part));
        self.shows(film)
    }

    fn shows(&mut self, film: &Mutex<Film>) -> bool {
        if self.said != Some(self.asked) || self.is_choosing() {
            return false;
        }
        let Some((id, picture, part)) = self.last.clone().filter(|(id, ..)| id.wrapping_sub(self.first) < u32::MAX / 2) else {
            return false;
        };
        if let Some(shape) = self.shape.take() {
            let same = film.lock().unwrap().shot.is_same(&shape);
            if same {
                film.lock().unwrap().shot = shape;
            } else {
                // It went there by itself: on to a window that opened, or
                // back to one that was seen before.
                let side = match &shape.window {
                    None => 0,
                    _ if film.lock().unwrap().shot.picture.is_none() => 0,
                    Some(window) if self.kept.iter().any(|shot| is(shot, window.id)) => -1,
                    Some(_) => 1,
                };
                // Another connection is to go on there.
                if let (Look::Window { id, .. }, Some(window)) = (&mut self.look, &shape.window) {
                    *id = window.id;
                }
                self.swap(shape, side, film);
            }
        }
        let mut film = film.lock().unwrap();
        (film.shot.picture, film.shot.part) = (Some(picture), part);
        film.count += 1;
        self.id = Some(id);
        true
    }

    /// These are open now.
    pub fn open(&mut self, windows: &[Window]) {
        self.windows = windows.to_vec();
        self.kept.retain(|shot| shot.window.as_ref().is_none_or(|window| windows.iter().any(|w| w.id == window.id)));
        self.small.retain(|id, _| windows.iter().any(|window| window.id == *id));
    }

    /// How one of them looks.
    pub fn small(&mut self, window: u32, picture: &[u8]) {
        self.small.insert(window, picture.to_vec());
    }
}

#[cfg(test)]
mod tests {
    use comet_link::wire::Area;

    use super::*;

    fn window(id: u32) -> Window {
        let place = Area { x: 0.0, y: 0.0, wide: 500.0, high: 800.0 };
        Window { id, app: "a".into(), name: "A".into(), title: String::new(), place }
    }

    fn at(id: u32) -> Look {
        Look::Window { id, room: None }
    }

    fn shape(id: u32) -> Shot {
        Shot::of(window(id), (500.0, 800.0))
    }

    /// The name of the picture is its number.
    fn picture(n: u8) -> Picture {
        Picture::Still(Arc::new(Still { width: 1, height: 1, pixels: vec![n; 4] }))
    }

    /// Which window shows, by which picture, and how it came.
    fn seen(film: &Mutex<Film>) -> (Option<u32>, Option<u8>, u64, i8) {
        let film = film.lock().unwrap();
        let which = film.shot.picture.as_ref().map(|picture| match picture {
            Picture::Still(still) => still.pixels[0],
            Picture::Film(_) => unreachable!(),
        });
        (film.shot.window.as_ref().map(|window| window.id), which, film.turn, film.side)
    }

    #[test]
    fn only_what_was_asked_for_shows() {
        let film = Mutex::new(Film::default());
        let mut looks = Looks::new(Look::Choose);
        looks.anew(true);
        looks.open(&[window(1), window(2)]);
        assert_eq!(looks.turns(at(1), 0, &film), 1);
        assert_eq!(seen(&film), (Some(1), None, 1, 0));
        assert!(!looks.becomes(shape(1), 1, 5, &film));
        assert!(looks.has(5, picture(5), None, &film) && looks.has(6, picture(6), None, &film));
        // The next one is asked for: what still comes is of the first.
        assert_eq!(looks.turns(at(2), 1, &film), 2);
        assert_eq!(seen(&film), (Some(2), None, 2, 1));
        assert!(!looks.has(7, picture(7), None, &film));
        assert!(!looks.becomes(shape(1), 1, 7, &film), "an answer to the look before");
        assert_eq!((looks.id, seen(&film)), (None, (Some(2), None, 2, 1)));
        // Its picture is there before it is said what it is, and is the only
        // one: nothing happens there.
        assert!(!looks.has(8, picture(8), None, &film));
        assert!(looks.becomes(shape(2), 2, 8, &film));
        assert_eq!((looks.id, seen(&film)), (Some(8), (Some(2), Some(8), 2, 1)));
        // Back to the first, as it was last. The picture of the other is not
        // taken for one of it.
        looks.turns(at(1), -1, &film);
        assert_eq!(seen(&film), (Some(1), Some(6), 3, -1));
        assert!(!looks.becomes(shape(1), 3, 9, &film));
        assert_eq!(seen(&film), (Some(1), Some(6), 3, -1));
        assert!(looks.has(9, picture(9), None, &film));
        assert_eq!(seen(&film), (Some(1), Some(9), 3, -1));
    }

    #[test]
    fn the_computer_goes_on_by_itself() {
        let film = Mutex::new(Film::default());
        let mut looks = Looks::new(at(1));
        looks.anew(true);
        looks.becomes(shape(1), 0, 0, &film);
        looks.has(0, picture(0), None, &film);
        assert_eq!(seen(&film), (Some(1), Some(0), 1, 0));
        looks.becomes(shape(2), 0, 3, &film);
        assert_eq!(seen(&film).0, Some(1), "until there is a picture of it");
        looks.has(3, picture(3), None, &film);
        assert_eq!((seen(&film), looks.look()), ((Some(2), Some(3), 2, 1), at(2)));
        looks.becomes(shape(1), 0, 4, &film);
        looks.has(4, picture(4), None, &film);
        assert_eq!(seen(&film), (Some(1), Some(4), 3, -1));
        // Another size is not another window.
        looks.becomes(Shot::of(window(1), (700.0, 800.0)), 0, 5, &film);
        looks.has(5, picture(5), None, &film);
        assert_eq!((seen(&film), film.lock().unwrap().shot.width), ((Some(1), Some(5), 3, -1), 700));
        // It is closed: not kept.
        looks.open(&[window(1)]);
        looks.turns(at(2), 1, &film);
        assert_eq!(seen(&film), (None, None, 4, 1));
    }

    #[test]
    fn a_display_of_its_own_is_not_the_desktop() {
        let film = Mutex::new(Film::default());
        let mut looks = Looks::new(Look::Whole);
        looks.anew(true);
        let display = |display| Shot { width: 800, height: 600, display, ..Shot::default() };
        looks.becomes(display(1), 0, 0, &film);
        looks.has(0, picture(0), None, &film);
        let phone = Look::Phone { size: (520.0, 1000.0), under: 100.0, split: false };
        let n = looks.turns(phone, 1, &film);
        let own = |film: &Mutex<Film>| film.lock().unwrap().shot.own;
        assert_eq!((own(&film), seen(&film)), (true, (None, None, 2, 1)));
        looks.becomes(display(7), n, 1, &film);
        looks.has(1, picture(1), None, &film);
        assert_eq!((own(&film), seen(&film)), (true, (None, Some(1), 2, 1)));
        // Made anew it is still the same; and the desktop is as it was.
        looks.becomes(display(8), n, 2, &film);
        looks.has(2, picture(2), None, &film);
        assert_eq!(seen(&film), (None, Some(2), 2, 1));
        looks.turns(Look::Whole, -1, &film);
        assert_eq!((own(&film), seen(&film)), (false, (None, Some(0), 3, -1)));
        looks.turns(at(1), 1, &film);
        looks.turns(phone, -1, &film);
        assert_eq!((own(&film), seen(&film).1), (true, Some(2)));
    }

    #[test]
    fn an_older_computer_shows_its_display() {
        let film = Mutex::new(Film::default());
        let mut looks = Looks::new(Look::Choose);
        looks.anew(false);
        let display = |display| Shot { width: 800, height: 600, display, ..Shot::default() };
        assert!(!looks.has(0, picture(0), None, &film));
        assert!(looks.becomes(display(1), 0, 0, &film));
        assert!(looks.has(1, picture(1), None, &film));
        // The next picture is taken to be of the other one.
        assert!(!looks.becomes(display(2), 0, 0, &film));
        assert!(looks.has(2, picture(2), None, &film));
        assert_eq!((seen(&film).1, film.lock().unwrap().shot.display), (Some(2), 2));
    }
}
