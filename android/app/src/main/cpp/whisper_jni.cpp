#include <jni.h>
#include <whisper.h>

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cstdio>
#include <memory>
#include <mutex>
#include <string>
#include <unordered_map>
#include <vector>

namespace {

struct Decoder {
    whisper_context* ctx = nullptr;
    std::mutex run_mutex;
    std::mutex token_mutex;
    std::shared_ptr<std::atomic<bool>> token;

    ~Decoder() {
        if (ctx != nullptr) {
            whisper_free(ctx);
            ctx = nullptr;
        }
    }
};

std::mutex g_registry_mutex;
std::unordered_map<jlong, std::shared_ptr<Decoder>> g_decoders;
jlong g_next_handle = 1;

void silent_log(ggml_log_level, const char*, void*) {}

void silence_whisper_logs() {
    static std::once_flag once;
    std::call_once(once, []() { whisper_log_set(silent_log, nullptr); });
}

std::shared_ptr<Decoder> find_decoder(jlong handle) {
    std::lock_guard<std::mutex> lock(g_registry_mutex);
    auto found = g_decoders.find(handle);
    if (found == g_decoders.end()) return nullptr;
    return found->second;
}

bool abort_callback(void* data) {
    auto* token = static_cast<std::atomic<bool>*>(data);
    return token != nullptr && token->load(std::memory_order_relaxed);
}

jstring utf8_to_jstring(JNIEnv* env, const std::string& utf8) {
    std::u16string utf16;
    utf16.reserve(utf8.size());
    const auto* bytes = reinterpret_cast<const unsigned char*>(utf8.data());
    const size_t size = utf8.size();
    size_t index = 0;
    while (index < size) {
        uint32_t code_point = 0;
        const unsigned char first = bytes[index];
        if (first < 0x80) {
            code_point = first;
            index += 1;
        } else if ((first & 0xE0) == 0xC0 && index + 1 < size) {
            code_point = ((first & 0x1F) << 6) | (bytes[index + 1] & 0x3F);
            index += 2;
        } else if ((first & 0xF0) == 0xE0 && index + 2 < size) {
            code_point = ((first & 0x0F) << 12) | ((bytes[index + 1] & 0x3F) << 6) |
                         (bytes[index + 2] & 0x3F);
            index += 3;
        } else if ((first & 0xF8) == 0xF0 && index + 3 < size) {
            code_point = ((first & 0x07) << 18) | ((bytes[index + 1] & 0x3F) << 12) |
                         ((bytes[index + 2] & 0x3F) << 6) | (bytes[index + 3] & 0x3F);
            index += 4;
        } else {
            code_point = 0xFFFD;
            index += 1;
        }
        if (code_point <= 0xFFFF) {
            if (code_point >= 0xD800 && code_point <= 0xDFFF) code_point = 0xFFFD;
            utf16.push_back(static_cast<char16_t>(code_point));
        } else if (code_point <= 0x10FFFF) {
            code_point -= 0x10000;
            utf16.push_back(static_cast<char16_t>(0xD800 + (code_point >> 10)));
            utf16.push_back(static_cast<char16_t>(0xDC00 + (code_point & 0x3FF)));
        } else {
            utf16.push_back(static_cast<char16_t>(0xFFFD));
        }
    }
    return env->NewString(reinterpret_cast<const jchar*>(utf16.data()), static_cast<jsize>(utf16.size()));
}

jobjectArray string_array(JNIEnv* env, const std::vector<std::string>& items) {
    jclass string_class = env->FindClass("java/lang/String");
    if (string_class == nullptr) return nullptr;
    jobjectArray array = env->NewObjectArray(static_cast<jsize>(items.size()), string_class, nullptr);
    env->DeleteLocalRef(string_class);
    if (array == nullptr) return nullptr;
    for (size_t index = 0; index < items.size(); ++index) {
        jstring item = utf8_to_jstring(env, items[index]);
        if (item == nullptr) {
            env->DeleteLocalRef(array);
            return nullptr;
        }
        env->SetObjectArrayElement(array, static_cast<jsize>(index), item);
        env->DeleteLocalRef(item);
        if (env->ExceptionCheck()) {
            env->DeleteLocalRef(array);
            return nullptr;
        }
    }
    return array;
}

}  // namespace

extern "C" JNIEXPORT jlong JNICALL
Java_dev_basa_android_meetings_WhisperSpeechKt_nativeLoad(JNIEnv* env, jclass, jstring jpath) {
    if (env == nullptr || jpath == nullptr) return 0;
    const char* path_chars = env->GetStringUTFChars(jpath, nullptr);
    if (path_chars == nullptr) return 0;
    std::string path(path_chars);
    env->ReleaseStringUTFChars(jpath, path_chars);
    if (path.empty()) return 0;

    silence_whisper_logs();

    whisper_context_params params = whisper_context_default_params();
    params.use_gpu = false;
    whisper_context* ctx = whisper_init_from_file_with_params(path.c_str(), params);
    if (ctx == nullptr) return 0;

    auto decoder = std::make_shared<Decoder>();
    decoder->ctx = ctx;
    std::lock_guard<std::mutex> lock(g_registry_mutex);
    const jlong handle = g_next_handle++;
    g_decoders.emplace(handle, std::move(decoder));
    return handle;
}

extern "C" JNIEXPORT void JNICALL
Java_dev_basa_android_meetings_WhisperSpeechKt_nativeFree(JNIEnv*, jclass, jlong handle) {
    std::shared_ptr<Decoder> decoder;
    {
        std::lock_guard<std::mutex> lock(g_registry_mutex);
        auto found = g_decoders.find(handle);
        if (found != g_decoders.end()) {
            decoder = found->second;
            g_decoders.erase(found);
        }
    }
    // Dropping the last reference waits for any in-flight abort lookup or decode to finish before whisper_free.
}

extern "C" JNIEXPORT void JNICALL
Java_dev_basa_android_meetings_WhisperSpeechKt_nativeAbort(JNIEnv*, jclass, jlong handle) {
    auto decoder = find_decoder(handle);
    if (!decoder) return;
    std::shared_ptr<std::atomic<bool>> token;
    {
        std::lock_guard<std::mutex> lock(decoder->token_mutex);
        token = decoder->token;
    }
    if (token) token->store(true, std::memory_order_relaxed);
}

extern "C" JNIEXPORT jobjectArray JNICALL
Java_dev_basa_android_meetings_WhisperSpeechKt_nativeDecode(
    JNIEnv* env,
    jclass,
    jlong handle,
    jfloatArray jsamples,
    jint threads,
    jstring jlanguage) {
    if (env == nullptr || jsamples == nullptr || jlanguage == nullptr) return nullptr;
    auto decoder = find_decoder(handle);
    if (!decoder || decoder->ctx == nullptr) return nullptr;

    const jsize sample_count = env->GetArrayLength(jsamples);
    if (sample_count < 0) return nullptr;
    if (sample_count == 0) return string_array(env, {});

    std::vector<float> samples(static_cast<size_t>(sample_count));
    env->GetFloatArrayRegion(jsamples, 0, sample_count, samples.data());
    if (env->ExceptionCheck()) return nullptr;

    const char* language_chars = env->GetStringUTFChars(jlanguage, nullptr);
    if (language_chars == nullptr) return nullptr;
    std::string language(language_chars);
    env->ReleaseStringUTFChars(jlanguage, language_chars);
    if (language.empty()) return nullptr;

    int thread_count = static_cast<int>(threads);
    thread_count = std::max(1, std::min(4, thread_count));

    whisper_full_params params = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    params.n_threads = thread_count;
    params.translate = false;
    params.no_context = true;
    params.no_timestamps = false;
    params.single_segment = false;
    params.print_special = false;
    params.print_progress = false;
    params.print_realtime = false;
    params.print_timestamps = false;
    params.detect_language = false;
    params.language = language.c_str();

    std::lock_guard<std::mutex> run_lock(decoder->run_mutex);
    auto token = std::make_shared<std::atomic<bool>>(false);
    {
        std::lock_guard<std::mutex> token_lock(decoder->token_mutex);
        decoder->token = token;
    }
    params.abort_callback = abort_callback;
    params.abort_callback_user_data = token.get();

    const int result = whisper_full(decoder->ctx, params, samples.data(), sample_count);
    {
        std::lock_guard<std::mutex> token_lock(decoder->token_mutex);
        if (decoder->token == token) decoder->token.reset();
    }
    if (result != 0) return nullptr;
    if (token->load(std::memory_order_relaxed)) return nullptr;

    const int segment_count = whisper_full_n_segments(decoder->ctx);
    if (segment_count < 0) return nullptr;
    std::vector<std::string> segments;
    segments.reserve(static_cast<size_t>(segment_count));
    for (int index = 0; index < segment_count; ++index) {
        const int64_t start = whisper_full_get_segment_t0(decoder->ctx, index);
        const int64_t end = whisper_full_get_segment_t1(decoder->ctx, index);
        const char* text = whisper_full_get_segment_text(decoder->ctx, index);
        char prefix[96];
        const int written = std::snprintf(
            prefix, sizeof(prefix), "%lld\t%lld\t", static_cast<long long>(start), static_cast<long long>(end));
        if (written <= 0) continue;
        std::string item(prefix);
        if (text != nullptr) item.append(text);
        segments.push_back(std::move(item));
    }
    return string_array(env, segments);
}

extern "C" JNIEXPORT jobjectArray JNICALL
Java_dev_basa_android_meetings_WhisperSpeechKt_nativeLanguages(JNIEnv* env, jclass) {
    if (env == nullptr) return nullptr;
    const int max_id = whisper_lang_max_id();
    if (max_id < 0) return nullptr;
    std::vector<std::string> languages;
    languages.reserve(static_cast<size_t>(max_id + 1));
    for (int id = 0; id <= max_id; ++id) {
        const char* code = whisper_lang_str(id);
        if (code != nullptr && code[0] != '\0') languages.emplace_back(code);
    }
    return string_array(env, languages);
}
