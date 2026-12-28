//! Kompas, mezclador de DJ. El motor (`engine`, `dsp`, `track`, `audio`) no depende de
//! la interfaz (`ui`): se puede probar, reutilizar o controlar desde MIDI sin ella.

#[macro_use]
pub mod language;

pub mod analysis;
pub mod audio;
pub mod catalog;
pub mod cd;
pub mod clock;
pub mod controls;
pub mod direct;
pub mod drums;
pub mod dsp;
pub mod engine;
pub mod eq;
pub mod filter;
pub mod fx;
pub mod grid;
pub mod kits;
pub mod library;
pub mod lists;
pub mod looper;
pub mod loudness;
pub mod midi;
pub mod notes;
pub mod parts;
pub mod phones;
pub mod preview;
mod reader;
pub mod recorder;
pub mod remix;
pub mod sequence;
pub mod sets;
pub mod settings;
pub mod smart;
pub mod stems;
pub mod stretch;
pub mod tonality;
pub mod track;
pub mod ui;
pub mod waveform;
