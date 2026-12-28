//! JNI entry points used by `TinySpeech.kt`.
//!
//! Every exported function catches panics so none can cross the JNI boundary.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{JNI_FALSE, JNI_TRUE, jboolean, jint, jlong};

use crate::{Engine, Stream};

struct NativeEngine {
    engine: Engine,
}

fn jstring(env: &mut JNIEnv, value: &JString) -> Option<String> {
    env.get_string(value).ok().map(Into::into)
}

fn null_string<'local>() -> JString<'local> {
    JString::default()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeLoad<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    asr: JString<'local>,
    vad: JString<'local>,
    threads: jint,
) -> jlong {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(asr) = jstring(&mut env, &asr) else {
            return 0;
        };
        let Some(vad) = jstring(&mut env, &vad) else {
            return 0;
        };
        match Engine::load(Path::new(&asr), Path::new(&vad), threads.max(1) as usize) {
            Ok(engine) => Box::into_raw(Box::new(NativeEngine { engine })) as jlong,
            Err(_) => 0,
        }
    }))
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeFree<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if handle != 0 {
            // SAFETY: handle came from nativeLoad's Box::into_raw and is freed exactly once.
            drop(unsafe { Box::from_raw(handle as *mut NativeEngine) });
        }
    }));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeStart<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    handle: jlong,
    language: JString<'local>,
    beam: jint,
) -> jlong {
    catch_unwind(AssertUnwindSafe(|| {
        if handle == 0 {
            return 0;
        }
        let Some(language) = jstring(&mut env, &language) else {
            return 0;
        };
        // SAFETY: handle is a live pointer created by nativeLoad and not freed during the call.
        let native = unsafe { &*(handle as *const NativeEngine) };
        match native.engine.start(&language, beam.max(1) as usize) {
            Ok(stream) => Box::into_raw(Box::new(stream)) as jlong,
            Err(_) => 0,
        }
    }))
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeClose<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    stream: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if stream != 0 {
            // SAFETY: stream came from nativeStart's Box::into_raw and is closed exactly once.
            drop(unsafe { Box::from_raw(stream as *mut Stream) });
        }
    }));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativePush<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    stream: jlong,
    samples: JFloatArray<'local>,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| {
        if stream == 0 {
            return JNI_FALSE;
        }
        let length = match env.get_array_length(&samples) {
            Ok(length) if length > 0 => length as usize,
            Ok(_) => return JNI_TRUE,
            Err(_) => return JNI_FALSE,
        };
        let mut buffer = vec![0.0f32; length];
        if env
            .get_float_array_region(&samples, 0, &mut buffer)
            .is_err()
        {
            return JNI_FALSE;
        }
        // SAFETY: stream is a live pointer created by nativeStart and closed after use.
        let stream = unsafe { &mut *(stream as *mut Stream) };
        stream.push(&buffer);
        JNI_TRUE
    }))
    .unwrap_or(JNI_FALSE)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeNext<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    stream: jlong,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        if stream == 0 {
            return null_string();
        }
        // SAFETY: stream is a live pointer created by nativeStart and closed after use.
        let stream = unsafe { &mut *(stream as *mut Stream) };
        let Some(piece) = stream.next_piece() else {
            return null_string();
        };
        let encoded = format!(
            "{}\t{}\t{}\t{}",
            piece.start_frame, piece.end_frame, piece.position_frame, piece.text
        );
        env.new_string(encoded).unwrap_or_else(|_| null_string())
    }))
    .unwrap_or_else(|_| null_string())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_basa_android_meetings_TinySpeechKt_nativeFinish<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    stream: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if stream != 0 {
            // SAFETY: stream is a live pointer created by nativeStart and closed after use.
            let stream = unsafe { &mut *(stream as *mut Stream) };
            stream.finish();
        }
    }));
}
