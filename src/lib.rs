//! Kompas, mezclador de DJ. El motor (`engine`, `dsp`, `track`, `audio`) no depende de
//! la interfaz (`ui`): se puede probar, reutilizar o controlar desde MIDI sin ella.

pub mod audio;
pub mod controls;
pub mod dsp;
pub mod engine;
pub mod library;
pub mod settings;
pub mod track;
pub mod ui;
pub mod waveform;
