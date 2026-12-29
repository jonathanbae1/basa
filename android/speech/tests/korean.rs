use std::fs;
use std::path::{Path, PathBuf};

use basa_speech::{Engine, Piece, SAMPLE_RATE};

const SECOND: usize = SAMPLE_RATE as usize;

fn model_dir() -> PathBuf {
    std::env::var_os("BASA_TINYASR_MODELS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp/ta/s/models"))
}

fn pcm16(pair: &[u8]) -> f32 {
    i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.0
}

/// Reads a 16 kHz mono PCM16 WAV and returns its samples as f32 in [-1, 1].
fn read_wav(path: &Path) -> Vec<f32> {
    let bytes =
        fs::read(path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    assert!(
        bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE",
        "not a WAV: {}",
        path.display()
    );
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let length = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let body_start = offset + 8;
        let body_end = body_start.saturating_add(length).min(bytes.len());
        if id == b"data" {
            return bytes[body_start..body_end]
                .chunks_exact(2)
                .map(pcm16)
                .collect();
        }
        offset = body_end + (length & 1);
    }
    panic!("WAV has no data chunk: {}", path.display());
}

fn drain(stream: &mut basa_speech::Stream, out: &mut Vec<Piece>) {
    while let Some(piece) = stream.next_piece() {
        out.push(piece);
    }
}

fn transcribe_whole(engine: &Engine, language: &str, samples: &[f32]) -> Vec<Piece> {
    let mut stream = engine.start(language, 4).expect("start stream");
    stream.push(samples);
    stream.finish();
    let mut out = Vec::new();
    drain(&mut stream, &mut out);
    out
}

/// Reads the recording in pieces of `chunk` samples, exactly as the app does.
fn transcribe_in_pieces(
    engine: &Engine,
    language: &str,
    samples: &[f32],
    chunk: usize,
) -> Vec<Piece> {
    let mut stream = engine.start(language, 4).expect("start stream");
    let mut out = Vec::new();
    for piece in samples.chunks(chunk) {
        stream.push(piece);
        drain(&mut stream, &mut out);
    }
    stream.finish();
    drain(&mut stream, &mut out);
    out
}

fn joined(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|piece| piece.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn korean_clip_and_long_pieces_match_whole() {
    let dir = model_dir();
    let asr = dir.join("ko.tzf");
    let vad = dir.join("silero_vad.onnx");
    if !asr.is_file() || !vad.is_file() {
        eprintln!(
            "skipping TinyASR host test: put ko.tzf and silero_vad.onnx in {} or set BASA_TINYASR_MODELS",
            dir.display()
        );
        return;
    }

    let engine = Engine::load(&asr, &vad, 4).expect("load pinned Korean model");

    let clip_path = Path::new("/tmp/h0.wav");
    if clip_path.is_file() {
        let clip = read_wav(clip_path);
        let pieces = transcribe_whole(&engine, "ko", &clip);
        assert!(!pieces.is_empty(), "the Korean clip produced no words");
        let text = joined(&pieces);
        assert!(
            text.chars()
                .any(|character| ('\u{AC00}'..='\u{D7A3}').contains(&character)),
            "expected Hangul in the Korean transcript, got: {text}"
        );
        assert!(
            pieces
                .iter()
                .all(|piece| piece.end_frame >= piece.start_frame)
        );
    }

    let mut clips: Vec<PathBuf> = fs::read_dir("/tmp")
        .expect("read /tmp")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            name.starts_with('h') && name.ends_with(".wav")
        })
        .collect();
    clips.sort();
    if clips.is_empty() {
        eprintln!("skipping piece comparison: no /tmp/h*.wav clips on this machine");
        return;
    }

    let mut long = Vec::new();
    for path in &clips {
        long.extend(read_wav(path));
    }
    assert!(
        long.len() > 60 * SECOND,
        "expected the joined clips to be over a minute long"
    );

    // Round-trip through a raw PCM file the way the app reads its recordings, then compare reading
    // it whole against several piece sizes, including odd sizes that cut across 40 ms frames.
    let root = std::env::temp_dir().join(format!("basa-speech-test-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let raw = root.join("long.pcm");
    {
        let bytes: Vec<u8> = long
            .iter()
            .flat_map(|sample| {
                let value = (sample.clamp(-1.0, 1.0) * 32768.0)
                    .round()
                    .clamp(-32768.0, 32767.0) as i16;
                value.to_le_bytes()
            })
            .collect();
        fs::write(&raw, bytes).unwrap();
    }
    let from_file: Vec<f32> = fs::read(&raw).unwrap().chunks_exact(2).map(pcm16).collect();
    assert_eq!(from_file.len(), long.len());

    let whole = transcribe_whole(&engine, "ko", &from_file);
    assert!(!whole.is_empty());
    for chunk in [SECOND, SECOND / 3, SECOND * 2 + 160, 4096] {
        let pieces = transcribe_in_pieces(&engine, "ko", &from_file, chunk);
        assert_eq!(
            joined(&whole),
            joined(&pieces),
            "chunk size {chunk} changed the text"
        );
        assert_eq!(whole, pieces, "chunk size {chunk} changed the pieces");
    }

    fs::remove_dir_all(&root).unwrap();
}
