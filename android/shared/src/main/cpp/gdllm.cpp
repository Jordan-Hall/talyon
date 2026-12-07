// A small JNI wrapper over llama.cpp for the on-device assistant: load a GGUF,
// generate text (optionally grammar-constrained), unload. CPU only. Nothing
// here touches the network.
#include <jni.h>
#include <android/log.h>

#include <atomic>
#include <mutex>
#include <string>
#include <vector>

#include "llama.h"

#define TAG "gdllm"

namespace {

struct Handle {
    llama_model * model = nullptr;
    llama_context * ctx = nullptr;
    int threads = 4;
    std::atomic<bool> cancel{false};
    std::mutex run;  // one generation at a time per model
};

std::once_flag backend_once;

bool abort_cb(void * data) { return static_cast<Handle *>(data)->cancel.load(); }

std::string to_std(JNIEnv * env, jstring s) {
    if (!s) return {};
    const char * c = env->GetStringUTFChars(s, nullptr);
    std::string out(c ? c : "");
    if (c) env->ReleaseStringUTFChars(s, c);
    return out;
}

// Length of the longest prefix that is whole, valid UTF-8 (tokens can split a
// character, and a lone bad byte would make NewStringUTF unsafe).
size_t valid_utf8_prefix(const std::string & s) {
    size_t i = 0;
    while (i < s.size()) {
        unsigned char c = static_cast<unsigned char>(s[i]);
        size_t need = c < 0x80 ? 0 : (c >> 5) == 6 ? 1 : (c >> 4) == 14 ? 2 : (c >> 3) == 30 ? 3 : 99;
        if (need == 99 || i + need >= s.size()) break;
        for (size_t k = 1; k <= need; k++) if ((static_cast<unsigned char>(s[i + k]) & 0xC0) != 0x80) return i;
        i += need + 1;
    }
    return i;
}

// Reads the model's output as UTF-8; tokens may split a character, so the raw
// bytes are collected and only the valid prefix is returned to Java.
std::string generate(Handle * h, const std::string & prompt, const std::string & grammar, int max_tokens, float temp) {
    std::lock_guard<std::mutex> lock(h->run);
    h->cancel = false;
    const llama_vocab * vocab = llama_model_get_vocab(h->model);
    llama_memory_clear(llama_get_memory(h->ctx), true);

    int n = -llama_tokenize(vocab, prompt.c_str(), (int32_t) prompt.size(), nullptr, 0, true, true);
    if (n <= 0) return {};
    std::vector<llama_token> toks(n);
    if (llama_tokenize(vocab, prompt.c_str(), (int32_t) prompt.size(), toks.data(), n, true, true) < 0) return {};
    const int n_ctx = (int) llama_n_ctx(h->ctx);
    if (n >= n_ctx - 8) return {};
    if (max_tokens > n_ctx - n) max_tokens = n_ctx - n;

    llama_sampler * chain = llama_sampler_chain_init(llama_sampler_chain_default_params());
    if (!grammar.empty()) {
        llama_sampler * g = llama_sampler_init_grammar(vocab, grammar.c_str(), "root");
        if (!g) {
            llama_sampler_free(chain);
            return {};
        }
        llama_sampler_chain_add(chain, g);
    }
    if (temp > 0.0f) {
        llama_sampler_chain_add(chain, llama_sampler_init_temp(temp));
        llama_sampler_chain_add(chain, llama_sampler_init_dist(1234));
    } else {
        llama_sampler_chain_add(chain, llama_sampler_init_greedy());
    }

    std::string out;
    llama_batch batch = llama_batch_get_one(toks.data(), (int32_t) toks.size());
    llama_token t = 0;
    for (int i = 0; i < max_tokens; i++) {
        if (h->cancel.load()) break;
        if (llama_decode(h->ctx, batch) != 0) break;
        t = llama_sampler_sample(chain, h->ctx, -1);
        if (llama_vocab_is_eog(vocab, t)) break;
        char buf[256];
        int len = llama_token_to_piece(vocab, t, buf, sizeof(buf), 0, false);
        if (len > 0) out.append(buf, (size_t) len);
        batch = llama_batch_get_one(&t, 1);
    }
    llama_sampler_free(chain);
    out.resize(valid_utf8_prefix(out));
    return out;
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL Java_com_golddesk_mobile_engine_LocalModel_nativeLoad(JNIEnv * env, jobject, jstring path, jint threads) {
    std::call_once(backend_once, [] { llama_backend_init(); });
    llama_model_params mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    mp.load_mode = LLAMA_LOAD_MODE_MMAP;  // this llama.cpp replaced use_mmap with a load mode
    std::string p = to_std(env, path);
    llama_model * model = llama_model_load_from_file(p.c_str(), mp);
    if (!model) {
        __android_log_print(ANDROID_LOG_ERROR, TAG, "model failed to load");
        return 0;
    }
    llama_context_params cp = llama_context_default_params();
    cp.n_ctx = 2048;
    cp.n_batch = 512;
    cp.n_threads = threads > 0 ? threads : 4;
    cp.n_threads_batch = cp.n_threads;
    llama_context * ctx = llama_init_from_model(model, cp);
    if (!ctx) {
        llama_model_free(model);
        return 0;
    }
    auto * h = new Handle();
    h->model = model;
    h->ctx = ctx;
    h->threads = cp.n_threads;
    llama_set_abort_callback(ctx, abort_cb, h);
    return reinterpret_cast<jlong>(h);
}

JNIEXPORT jstring JNICALL Java_com_golddesk_mobile_engine_LocalModel_nativeGenerate(
    JNIEnv * env, jobject, jlong handle, jstring prompt, jstring grammar, jint maxTokens, jfloat temperature) {
    auto * h = reinterpret_cast<Handle *>(handle);
    if (!h) return env->NewStringUTF("");
    std::string out = generate(h, to_std(env, prompt), to_std(env, grammar), maxTokens, temperature);
    return env->NewStringUTF(out.c_str());
}

JNIEXPORT void JNICALL Java_com_golddesk_mobile_engine_LocalModel_nativeCancel(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<Handle *>(handle);
    if (h) h->cancel = true;
}

JNIEXPORT void JNICALL Java_com_golddesk_mobile_engine_LocalModel_nativeUnload(JNIEnv *, jobject, jlong handle) {
    auto * h = reinterpret_cast<Handle *>(handle);
    if (!h) return;
    h->cancel = true;
    {
        std::lock_guard<std::mutex> lock(h->run);  // wait for a running generation to stop
    }
    llama_free(h->ctx);
    llama_model_free(h->model);
    delete h;
}

}  // extern "C"
