//! Carátulas de la lista. Se leen en otro hilo y solo las que están a la vista.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
};

use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::track;

const SIZE: u32 = 96;
/// Carátulas que se guardan en memoria.
const KEPT: usize = 600;

type Picture = Option<ColorImage>;

pub struct Covers {
    ctx: Context,
    /// `None` mientras se lee o si no tiene.
    known: HashMap<PathBuf, Option<TextureHandle>>,
    wanted: Sender<PathBuf>,
    found: Receiver<(PathBuf, Picture)>,
}

impl Covers {
    pub fn new(ctx: &Context) -> Self {
        let (wanted, requests) = channel::<PathBuf>();
        let (answer, found) = channel();
        let waker = ctx.clone();
        std::thread::spawn(move || {
            let mut pending = Vec::new();
            while let Ok(path) = requests.recv() {
                pending.push(path);
                // Lo último que se ha pedido es lo que se está viendo ahora.
                while let Some(path) = pending.pop() {
                    let picture = std::panic::catch_unwind(|| read(&path)).ok().flatten();
                    if answer.send((path, picture)).is_err() {
                        return;
                    }
                    waker.request_repaint();
                    pending.extend(requests.try_iter());
                }
            }
        });
        Self { ctx: ctx.clone(), known: HashMap::new(), wanted, found }
    }

    /// Recoge las que ya se han leído.
    pub fn receive(&mut self) {
        while let Ok((path, picture)) = self.found.try_recv() {
            if let Some(picture) = picture {
                let texture = self.ctx.load_texture("carátula", picture, TextureOptions::LINEAR);
                self.known.insert(path, Some(texture));
            }
        }
    }

    pub fn get(&mut self, path: &Path) -> Option<TextureHandle> {
        if let Some(cover) = self.known.get(path) {
            return cover.clone();
        }
        if self.known.len() > KEPT {
            self.known.clear();
        }
        self.known.insert(path.to_path_buf(), None);
        let _ = self.wanted.send(path.to_path_buf());
        None
    }
}

fn read(path: &Path) -> Picture {
    let data = track::cover(path)?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&data)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(6000), Some(6000));
    reader.limits(limits);
    let picture = reader.decode().ok()?.thumbnail(SIZE, SIZE).into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, picture.as_raw()))
}
