//! On-device speech recognition for Basa's Android app, backed by TinyASR.
//!
//! The app reads a raw PCM16 recording in pieces and pushes them into a [`Stream`], which never holds
//! the whole recording in memory. Each decoded piece reports its first and last word time and the
//! position where the next piece will start.

use std::path::Path;
use std::sync::Arc;

use tinyasr::{Models, Transcription};

/// Sample rate of every stream and recording (mono f32 in [-1, 1], 16 kHz).
pub const SAMPLE_RATE: u64 = 16_000;

/// One decoded piece (sentence or pause-bounded span) of a recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// First word's start, in 16 kHz frames from the start of the audio pushed into this stream.
    pub start_frame: u64,
    /// Last word's end, in 16 kHz frames from the start of the audio pushed into this stream.
    pub end_frame: u64,
    /// Where the next piece starts (the resume boundary), in 16 kHz frames.
    pub position_frame: u64,
    /// Words joined with spaces unless TinyASR marks a word as joined without one.
    pub text: String,
}

/// A loaded TinyASR model pair (one language model plus Silero VAD), shared by streams.
pub struct Engine {
    models: Arc<Models>,
}

impl Engine {
    /// Loads the `.tzf` recognizer and Silero VAD ONNX file. `threads` is at least one.
    pub fn load(asr: &Path, vad: &Path, threads: usize) -> Result<Engine, String> {
        let mut models = Models::load_file(asr, vad).map_err(str::to_owned)?;
        models.set_threads(threads.max(1));
        Ok(Engine {
            models: Arc::new(models),
        })
    }

    /// Starts one fixed-language transcription stream. Only one stream per engine should run at a time.
    pub fn start(&self, language: &str, beam: usize) -> Result<Stream, String> {
        let models = Arc::clone(&self.models);
        let pointer: *const Models = Arc::as_ptr(&models);
        // SAFETY: `models` is an `Arc<Models>`, so the `Models` allocation stays at `pointer` until the
        // clone stored in `Stream` is dropped. `Stream` declares `transcription` before `models`, and
        // Rust drops struct fields in declaration order, so the borrowed `Transcription` is dropped
        // before the last `Arc` reference this stream holds. The engine may keep its own reference too.
        let transcription = unsafe {
            let borrowed: &'static Models = &*pointer;
            std::mem::transmute::<Transcription<'_>, Transcription<'static>>(
                Transcription::new(borrowed, language, beam)?,
            )
        };
        Ok(Stream {
            transcription,
            _models: models,
        })
    }
}

/// One chunked transcription stream. Drop (or close over JNI) frees its working buffers.
pub struct Stream {
    // Field order is significant for drop order: the transcription borrows `models`, so it must drop first.
    transcription: Transcription<'static>,
    _models: Arc<Models>,
}

impl Stream {
    /// Pushes any number of 16 kHz mono float samples.
    pub fn push(&mut self, samples: &[f32]) {
        self.transcription.push(samples);
    }

    /// Marks end of audio so remaining pieces flush.
    pub fn finish(&mut self) {
        self.transcription.finish();
    }

    /// Returns the next decoded piece, or `None` when more audio is needed (or the stream is finished).
    pub fn next_piece(&mut self) -> Option<Piece> {
        let words = self.transcription.next()?;
        if words.is_empty() {
            return None;
        }
        let mut text = String::new();
        for word in &words {
            if !word.join && !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word.text);
        }
        let start = words.first().map(|word| word.start).unwrap_or(0.0).max(0.0);
        let end = words.last().map(|word| word.end).unwrap_or(0.0).max(0.0);
        Some(Piece {
            start_frame: (f64::from(start) * SAMPLE_RATE as f64).round() as u64,
            end_frame: (f64::from(end) * SAMPLE_RATE as f64).round() as u64,
            position_frame: self.position_frame(),
            text,
        })
    }

    /// Position of the next piece, in 16 kHz frames from the start of the audio pushed so far.
    pub fn position_frame(&self) -> u64 {
        (f64::from(self.transcription.position()) * SAMPLE_RATE as f64)
            .round()
            .max(0.0) as u64
    }
}

#[cfg(target_os = "android")]
mod jni_bridge;
