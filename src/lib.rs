//! Kompas, mezclador de DJ. El motor (`engine`, `dsp`, `track`, `audio`) no depende de
//! la interfaz (`ui`): se puede probar, reutilizar o controlar desde MIDI sin ella.

pub mod analysis;
pub mod audio;
pub mod catalog;
pub mod controls;
pub mod dsp;
pub mod engine;
pub mod fx;
pub mod grid;
pub mod library;
pub mod lists;
pub mod loudness;
pub mod notes;
pub mod recorder;
pub mod settings;
pub mod stretch;
pub mod tonality;
pub mod track;
pub mod ui;
pub mod waveform;
