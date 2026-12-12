// The executor's C++: a lean Hermes runtime (bytecode only — it cannot be
// handed source), one module evaluated once, and calls into `exact.answer`
// with strings. Storage uses Ibex2 bindings on this same runtime and the
// caller owns every completion and microtask checkpoint (LLP 1027 D9/D10).
//
// @ref LLP 1027 D3 (the executor) / D10 (what the module can use)
#include <hermes/hermes.h>
#ifdef EXACT_JS_OOM
#include <hermes/Public/JSOutOfMemoryError.h>
#endif
#include <jsi/jsi.h>
#include <ibex2_jsi.h>
#include <jsi/instrumentation.h>
#if defined(__linux__) && !defined(__ANDROID__)
#include <unicode/uloc.h>
#endif

#include <algorithm>
#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <new>
#include <string>
#include <vector>
#if defined(__aarch64__)
#include <arm_neon.h>
#endif

using namespace facebook;

namespace {

// Bytecode must outlive the evaluation that loaded it: Hermes keeps
// pointers into the buffer for as long as the code can run.
class OwnedBytes : public jsi::Buffer {
public:
  explicit OwnedBytes(std::vector<uint8_t> bytes) : bytes_(std::move(bytes)) {}
  size_t size() const override { return bytes_.size(); }
  const uint8_t *data() const override { return bytes_.data(); }

private:
  std::vector<uint8_t> bytes_;
};

// Bytecode its caller keeps until the runtime is destroyed (engine.rs: the
// binary's own, or the module's, which the engine holds), read in place.
// Hermes refuses a buffer that is not aligned for its file header; such a
// buffer is copied (`OwnedBytes`).
class BorrowedBytes : public jsi::Buffer {
public:
  BorrowedBytes(const uint8_t *data, size_t size) : data_(data), size_(size) {}
  size_t size() const override { return size_; }
  const uint8_t *data() const override { return data_; }

private:
  const uint8_t *data_;
  size_t size_;
};

// Bytecode the caller keeps for the runtime's life: lent when aligned, else copied.
static std::shared_ptr<jsi::Buffer> kept_bytecode(const uint8_t *data, size_t len) {
  if (reinterpret_cast<uintptr_t>(data) % 16 == 0)
    return std::make_shared<BorrowedBytes>(data, len);
  return std::make_shared<OwnedBytes>(std::vector<uint8_t>(data, data + len));
}

// (ctx, op, a, b, out) -> 0 with `out` null (undefined) or a malloc'd string.
// Strings cross with their lengths: a JavaScript string may hold U+0000.
typedef int (*HostFn)(void *ctx, uint32_t op, const char *a, size_t a_len, const char *b,
                      size_t b_len, char **out, size_t *out_len);
// (ctx, op, a, bytes, len, out): the host door for byte input (LLP 1069.005:
// a digest's data, a key's handle and a message to sign). Same result rules.
typedef int (*BytesFn)(void *ctx, uint32_t op, const char *a, const uint8_t *bytes, size_t len,
                       char **out);

struct CapturedString {
  std::string path;
  std::u16string value;
};

struct FreeDeleter {
  void operator()(char *p) const noexcept { std::free(p); }
};

struct CachedFn {
  const char *name;
  size_t len;
  std::unique_ptr<jsi::Function> fn;
};

typedef void (*ReserveFn)(void *ctx, size_t len);
typedef void (*ChunkFn)(void *ctx, bool ascii, const void *data, size_t num);

struct State {
  std::unique_ptr<facebook::hermes::HermesRuntime> rt;
  // Each console line with the method that wrote it (`log`, `warn`, …), or
  // empty for the runtime's own (console.js).
  std::vector<std::pair<std::string, std::string>> log;
  HostFn host;
  BytesFn bytes;
  void *ctx;
  // Destroy the adapter (and its JSI roots) before the runtime.
  std::unique_ptr<ibex2::jsi_adapter::Adapter> adapter;
  std::unique_ptr<jsi::Function> storage_promise;
  const void *grants;
  size_t capture_limit;
  size_t capture_bytes = 0;
  std::vector<CapturedString> captures;
  // Collections so far, Hermes' own and these: what the prelude stamps an
  // answer with when it begins (`__exact_gc_epoch`).
  int64_t gc_epoch = 0;
  // The prelude asked for a full collection after this call
  // (`__exact_gc_epoch(true)`): kept until a call that returns collects.
  bool collect_owed = false;
  // At the last full collection (collect_garbage): the heap's total
  // allocation then and what it held, all of it live.
  int64_t collected_at = 0;
  int64_t live = 0;
  std::atomic<bool> oom{false};
  std::vector<std::pair<uint64_t, jsi::WeakObject>> keys{};
  // The prelude's report of what the module's evaluation threw (js/src/errors.js), taken at hardening.
  std::unique_ptr<jsi::Function> evaluation_threw{};
  // Reused empty string argument and hardened prelude entrypoints; destroyed before `rt`.
  std::unique_ptr<jsi::String> empty_str{};
  std::vector<CachedFn> cached_fns{};
};

jsi::Function *find_cached_fn(State *state, const char *name, size_t name_len) {
  for (auto &entry : state->cached_fns) {
    if (entry.len == name_len && std::memcmp(entry.name, name, name_len) == 0) {
      return entry.fn.get();
    }
  }
  return nullptr;
}

// Convert a valid UTF-8 slice to a Hermes JS string, using NEON to fast-path
// pure ASCII (`createFromAscii`) and to widen ASCII runs inside large UTF-8
// payloads into UTF-16 (`createFromUtf16`) without Hermes' scalar UTF-8 loop.
jsi::String make_js_string(jsi::Runtime &rt, const uint8_t *p, size_t len) {
  if (len < 256) {
    return jsi::String::createFromUtf8(rt, p, len);
  }
  size_t i = 0;
#if defined(__aarch64__)
  while (i + 32 <= len) {
    uint8x16_t a = vld1q_u8(p + i);
    uint8x16_t b = vld1q_u8(p + i + 16);
    if (vmaxvq_u8(vorrq_u8(a, b)) >= 0x80) break;
    i += 32;
  }
  while (i + 16 <= len) {
    uint8x16_t v = vld1q_u8(p + i);
    if (vmaxvq_u8(v) >= 0x80) break;
    i += 16;
  }
#else
  while (i + 8 <= len) {
    uint64_t w;
    std::memcpy(&w, p + i, 8);
    if ((w & 0x8080808080808080ULL) != 0) break;
    i += 8;
  }
#endif
  while (i < len && p[i] < 0x80) i++;
  if (i == len) {
    return jsi::String::createFromAscii(rt, reinterpret_cast<const char *>(p), len);
  }
  std::unique_ptr<char16_t[]> buf(new (std::nothrow) char16_t[len]);
  if (!buf) {
    return jsi::String::createFromUtf8(rt, p, len);
  }
  char16_t *dst = buf.get();
  size_t k = 0;
#if defined(__aarch64__)
  while (k + 16 <= i) {
    uint8x16_t v = vld1q_u8(p + k);
    vst1q_u16(reinterpret_cast<uint16_t *>(dst + k), vmovl_u8(vget_low_u8(v)));
    vst1q_u16(reinterpret_cast<uint16_t *>(dst + k + 8), vmovl_u8(vget_high_u8(v)));
    k += 16;
  }
#endif
  while (k < i) {
    dst[k] = p[k];
    k++;
  }
  size_t out = i;
  while (i < len) {
#if defined(__aarch64__)
    if (p[i] < 0x80 && i + 16 <= len) {
      while (i + 16 <= len) {
        uint8x16_t v = vld1q_u8(p + i);
        if (vmaxvq_u8(v) >= 0x80) break;
        vst1q_u16(reinterpret_cast<uint16_t *>(dst + out), vmovl_u8(vget_low_u8(v)));
        vst1q_u16(reinterpret_cast<uint16_t *>(dst + out + 8), vmovl_u8(vget_high_u8(v)));
        out += 16;
        i += 16;
      }
      if (i == len) break;
    }
#endif
    uint8_t b0 = p[i];
    if (b0 < 0x80) {
      dst[out++] = b0;
      i += 1;
    } else if (b0 >= 0xC2 && b0 <= 0xDF && i + 1 < len && (p[i + 1] & 0xC0) == 0x80) {
      dst[out++] = static_cast<char16_t>(((b0 & 0x1Fu) << 6) | (p[i + 1] & 0x3Fu));
      i += 2;
    } else if ((b0 & 0xF0) == 0xE0 && i + 2 < len && (p[i + 1] & 0xC0) == 0x80 &&
               (p[i + 2] & 0xC0) == 0x80) {
      uint32_t cp =
          ((b0 & 0x0Fu) << 12) | ((p[i + 1] & 0x3Fu) << 6) | (p[i + 2] & 0x3Fu);
      if (cp < 0x800u || (cp >= 0xD800u && cp <= 0xDFFFu)) {
        return jsi::String::createFromUtf8(rt, p, len);
      }
      dst[out++] = static_cast<char16_t>(cp);
      i += 3;
    } else if (b0 >= 0xF0 && b0 <= 0xF4 && i + 3 < len && (p[i + 1] & 0xC0) == 0x80 &&
               (p[i + 2] & 0xC0) == 0x80 && (p[i + 3] & 0xC0) == 0x80) {
      uint32_t cp = ((b0 & 0x07u) << 18) | ((p[i + 1] & 0x3Fu) << 12) |
                    ((p[i + 2] & 0x3Fu) << 6) | (p[i + 3] & 0x3Fu);
      if (cp < 0x10000u || cp > 0x10FFFFu) {
        return jsi::String::createFromUtf8(rt, p, len);
      }
      cp -= 0x10000u;
      dst[out++] = static_cast<char16_t>(0xD800u + (cp >> 10));
      dst[out++] = static_cast<char16_t>(0xDC00u + (cp & 0x3FFu));
      i += 4;
    } else {
      return jsi::String::createFromUtf8(rt, p, len);
    }
  }
  return jsi::String::createFromUtf16(rt, dst, out);
}

// Sweep on the executor's thread: GC finalizers may run on Hermes' collector.
void release_keys(State *state) {
  auto &keys = state->keys;
  keys.erase(std::remove_if(keys.begin(), keys.end(), [state](auto &entry) {
    if (!entry.second.lock(*state->rt).isUndefined()) return false;
    char *out = nullptr;
    auto handle = std::to_string(entry.first);
    state->bytes(state->ctx, 10, handle.c_str(), nullptr, 0, &out);
    std::free(out);
    return true;
  }), keys.end());
}

constexpr size_t kLogLines = 256;

// A full collection, after which the heap holds only what is live.
void collect_garbage(State *state, const char *cause) {
  auto &instrumentation = state->rt->instrumentation();
  instrumentation.collectGarbage(cause);
  release_keys(state);
  auto info = instrumentation.getHeapInfo(false);
  state->collected_at = info["hermes_totalAllocatedBytes"];
  state->live = info["hermes_allocatedBytes"];
  state->gc_epoch = info["hermes_numCollections"] + info["hermes_yg_numCollections"];
}

// Hermes' young generation keeps every page it has touched (exact_js_harden),
// and Hades lets it grow over a session to its whole 4 MB segment: each young
// collection ends it at a share of the segment that starts at a half and grows
// by a tenth with every collection under 10 ms. A module that allocates a
// little per call collects here instead, between calls, once it has allocated
// half as much as it held live at the last full collection and at least
// kCollectEvery since. Its young generation then stays near its largest
// call's allocation plus kCollectEvery: euxy's boot (a 430 KB call, then a
// 760 KB one) kept 1.2 MB of it touched at 512 KB, and keeps 0.8 MB. A full
// collection's cost follows the live heap, so this is at most one per half
// that much allocation. The total counts what Hermes' own young collections
// already reclaimed, so after one this collects early, never late.
constexpr int64_t kCollectEvery = 256 << 10;

void collect_if_due(State *state) {
  auto info = state->rt->instrumentation().getHeapInfo(false);
  int64_t total = info["hermes_totalAllocatedBytes"];
  // Hermes' own collections within the call count too: one may have moved
  // an answer's value to the old generation.
  auto epoch = info["hermes_numCollections"] + info["hermes_yg_numCollections"];
  if (epoch != state->gc_epoch) release_keys(state);
  state->gc_epoch = epoch;
  if (total - state->collected_at >= std::max(kCollectEvery, state->live / 2))
    collect_garbage(state, "between calls");
}

void clear_captures(State *state) {
  state->captures.clear();
  state->capture_bytes = 0;
}

// The prelude captures and removes this binding before app initialization.
// Strings stay UTF-16 here: converting through JSI UTF-8 would replace lone
// surrogates which the existing JSON/serde seam rejects.
void install_capture(State *state) {
  auto &rt = *state->rt;
  rt.global().setProperty(rt, "__exact_capture_string",
      jsi::Function::createFromHostFunction(rt,
          jsi::PropNameID::forAscii(rt, "__exact_capture_string"), 2,
          [state](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args,
                  size_t count) -> jsi::Value {
            if (count != 2 || !args[0].isString() || !args[1].isString())
              throw jsi::JSError(rt, "result capture requires a path and string");
            auto path = args[0].getString(rt).utf8(rt);
            auto value = args[1].getString(rt).utf16(rt);
            const auto remaining = state->capture_limit - state->capture_bytes;
            if (path.size() > remaining || value.size() > (remaining-path.size())/sizeof(char16_t))
              throw jsi::JSError(rt, "result string captures exceed the module heap limit");
            state->capture_bytes += path.size() + value.size()*sizeof(char16_t);
            state->captures.push_back({std::move(path), std::move(value)});
            return jsi::Value::undefined();
          }));
  // The collections as of the last call's end, read when an answer begins;
  // `true` asks for a full collection when this call returns.
  rt.global().setProperty(rt, "__exact_gc_epoch",
      jsi::Function::createFromHostFunction(rt,
          jsi::PropNameID::forAscii(rt, "__exact_gc_epoch"), 1,
          [state](jsi::Runtime &, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
            if (count == 1 && args[0].isBool() && args[0].getBool()) state->collect_owed = true;
            return jsi::Value(static_cast<double>(state->gc_epoch));
          }));
}

char *dup(const std::string &s) {
  char *p = static_cast<char *>(std::malloc(s.size() + 1));
  std::memcpy(p, s.c_str(), s.size() + 1);
  return p;
}

void install_console(State *state) {
  jsi::Runtime &rt = *state->rt;
  rt.global().setProperty(rt, "__exact_log",
      jsi::Function::createFromHostFunction(
          rt, jsi::PropNameID::forAscii(rt, "__exact_log"), 2,
          [state](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args,
                  size_t count) -> jsi::Value {
            if (count != 2 || !args[0].isString() || !args[1].isString())
              throw jsi::JSError(rt, "console requires a formatted string and its method");
            auto line = args[0].getString(rt).utf8(rt);
            auto method = args[1].getString(rt).utf8(rt);
            if (state->log.size() >= kLogLines) state->log.erase(state->log.begin());
            state->log.emplace_back(std::move(method), std::move(line));
            return jsi::Value::undefined();
          }));
}

// `__exact_host(op, a, b)`: the one door into Rust — the prelude takes it
// off the global object and keeps it in a closure (LLP 1027 D1a, D10).
void install_host(State *state) {
  jsi::Runtime &rt = *state->rt;
  rt.global().setProperty(
      rt, "__exact_host",
      jsi::Function::createFromHostFunction(
          rt, jsi::PropNameID::forAscii(rt, "__exact_host"), 3,
          [state](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args,
                  size_t count) -> jsi::Value {
            if (count < 3 || !args[0].isNumber() || !args[1].isString() || !args[2].isString()) {
              throw jsi::JSError(rt, "__exact_host(op, a, b) takes a number and two strings");
            }
            std::string a = args[1].getString(rt).utf8(rt);
            std::string b = args[2].getString(rt).utf8(rt);
            char *out = nullptr;
            size_t out_len = 0;
            int status = state->host(state->ctx, static_cast<uint32_t>(args[0].getNumber()),
                                     a.data(), a.size(), b.data(), b.size(), &out, &out_len);
            std::unique_ptr<char, FreeDeleter> owned(out);
            if (status != 0) throw jsi::JSError(rt, out ? std::string(out, out_len) : std::string());
            if (!out) return jsi::Value::undefined();
            return make_js_string(rt, reinterpret_cast<const uint8_t *>(out), out_len);
          }));
}

// `__exact_bytes(op, a, arrayBuffer)`: the door for bytes, which the string
// door cannot carry (LLP 1069.005 D1). The prelude takes it too.
void install_bytes(State *state) {
  jsi::Runtime &rt = *state->rt;
  rt.global().setProperty(rt, "__exact_key", jsi::Function::createFromHostFunction(
      rt, jsi::PropNameID::forAscii(rt, "__exact_key"), 2,
      [state](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args, size_t count) -> jsi::Value {
        if (count != 2 || !args[0].isNumber() || !args[1].isObject())
          throw jsi::JSError(rt, "a native key needs its handle and owner");
        state->keys.emplace_back(static_cast<uint64_t>(args[0].getNumber()),
                                 jsi::WeakObject(rt, args[1].getObject(rt)));
        return jsi::Value::undefined();
      }));
  rt.global().setProperty(
      rt, "__exact_bytes",
      jsi::Function::createFromHostFunction(
          rt, jsi::PropNameID::forAscii(rt, "__exact_bytes"), 3,
          [state](jsi::Runtime &rt, const jsi::Value &, const jsi::Value *args,
                  size_t count) -> jsi::Value {
            if (count < 3 || !args[0].isNumber() || !args[1].isString() || !args[2].isObject() ||
                !args[2].getObject(rt).isArrayBuffer(rt)) {
              throw jsi::JSError(rt, "__exact_bytes(op, a, bytes) takes a number, a string and an ArrayBuffer");
            }
            std::string a = args[1].getString(rt).utf8(rt);
            auto buffer = args[2].getObject(rt).getArrayBuffer(rt);
            char *out = nullptr;
            int status = state->bytes(state->ctx, static_cast<uint32_t>(args[0].getNumber()),
                                      a.c_str(), buffer.data(rt), buffer.size(rt), &out);
            std::unique_ptr<char, FreeDeleter> owned(out);
            if (status != 0) throw jsi::JSError(rt, out ? std::string(out) : std::string());
            if (!out) return jsi::Value::undefined();
            return make_js_string(
                rt, reinterpret_cast<const uint8_t *>(out), std::strlen(out));
          }));
}

int fail(char **out, const std::string &message, int code) {
  if (out) *out = dup(message);
  return code;
}

// Status 4 is terminal: the owner drops all roots and the runtime. No
// cleanup call may execute JavaScript or collect after this status.
int out_of_memory(State *state, char **out) {
  state->oom = true;
  if (out && *out) { std::free(*out); *out = nullptr; }
  return fail(out, "held more than the " + std::to_string(state->capture_limit / (1 << 20)) +
                  " MiB a data module's heap may hold", 4);
}

}  // namespace

extern "C" {

void *exact_js_create(uint32_t max_heap_bytes, HostFn host, BytesFn bytes, void *ctx,
                      const uint8_t *console, size_t console_len,
                      const void *queue, const Ibex2Bindings *bindings,
                      const void *grants,
                      const ibex2::jsi_adapter::CompiledScript *scripts,
                      size_t script_count) {
  try {
    auto gc = ::hermes::vm::GCConfig::Builder().withMaxHeapSize(max_heap_bytes).build();
    auto config = ::hermes::vm::RuntimeConfig::Builder()
                      .withEnableEval(false)
                      .withMicrotaskQueue(true)
                      .withGCConfig(gc)
                      .build();
    auto rt = facebook::hermes::makeHermesRuntimeNoThrow(config);
    if (!rt) return nullptr;
    auto state = std::unique_ptr<State>(new State{std::move(rt), {}, host, bytes, ctx, nullptr,
                                               nullptr, grants, max_heap_bytes, 0, {}});
    state->empty_str = std::make_unique<jsi::String>(
        jsi::String::createFromAscii(*state->rt, "", 0));
    install_console(state.get());
    state->rt->evaluateJavaScript(kept_bytecode(console, console_len), "console.hbc");
    install_host(state.get());
    install_bytes(state.get());
    install_capture(state.get());
    state->adapter = std::make_unique<ibex2::jsi_adapter::Adapter>(*state->rt, queue);
    ibex2::jsi_adapter::InstallOptions options;
    options.abort_hooks = "__exact_ibex2_abort_hooks";
    options.headers_hooks = "__exact_ibex2_headers_hooks";
    options.events_hooks = "__exact_ibex2_events_hooks";
    options.defer_intrinsic_snapshot = true;
    constexpr auto groups = ibex2::jsi_adapter::GROUP_PURE |
                            ibex2::jsi_adapter::GROUP_CRYPTO |
                            ibex2::jsi_adapter::GROUP_EVENTS |
                            ibex2::jsi_adapter::GROUP_ABORT
#if defined(EXACT_JS_INTL)
                            | ibex2::jsi_adapter::GROUP_INTL
#endif
                            ;
    state->adapter->install_with(groups, bindings, scripts, script_count, options);
    return state.release();
  } catch (...) {
    return nullptr;
  }
}

int exact_js_load(void *h, const uint8_t *data, size_t len, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  try {
    state->rt->evaluateJavaScript(kept_bytecode(data, len), "app.hbc");
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    // Reported as a page reports it, an `error` event, while the thrown value exists (LLP 1175 D2).
    if (state->evaluation_threw) {
      try {
        state->evaluation_threw->call(*state->rt, e.value());
      } catch (const jsi::JSIException &) {
      }
    }
    std::string msg = e.getMessage();
    const std::string stack = e.getStack();
    size_t pos = 0, kept = 0;
    while (pos < stack.size() && kept < 6) {
      size_t end = stack.find('\n', pos);
      if (end == std::string::npos) end = stack.size();
      std::string line = stack.substr(pos, end - pos);
      if (!line.empty() && line.back() == '\r') line.pop_back();
      pos = end < stack.size() ? end + 1 : end;
      if (line.empty()) continue;
      if (kept == 0 && (line == msg || msg.find(line) != std::string::npos)) continue;
      msg += "\n";
      msg += line;
      kept++;
    }
    return fail(out, msg, 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// Trusted initialization only: no application code or microtasks run here.
int exact_js_install_storage(void *h, const uint8_t *sqlite, size_t sqlite_len, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  auto &rt = *state->rt;
  try {
    auto factory = rt.evaluateJavaScript(kept_bytecode(sqlite, sqlite_len), "storage-sqlite.hbc")
                       .getObject(rt).getFunction(rt);
    rt.global().setProperty(rt, "__exact_storage", state->adapter->storage(state->grants, factory));
    rt.global().getPropertyAsFunction(rt, "__exact_install_storage").call(rt);
    // The prelude captures storage in its closure; no capability-bearing
    // temporary may remain when hardening locks global property descriptors.
    auto reflect = rt.global().getPropertyAsObject(rt, "Reflect");
    auto remove = reflect.getPropertyAsFunction(rt, "deleteProperty");
    for (const char *name : {"__exact_storage", "__exact_install_storage"}) {
      if (!remove.call(rt, rt.global(), jsi::String::createFromUtf8(rt, name)).getBool())
        return fail(out, "storage initialization could not remove its temporary global", 1);
    }
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// Complete the trusted bootstrap on every runtime, whether it has storage or
// not. Application bytecode is evaluated only after this succeeds.
int exact_js_harden(void *h, const uint8_t *harden, size_t harden_len, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  try {
    auto &rt = *state->rt;
    // Keep the queue's Promise identity private to the native waiter.
    state->storage_promise = std::make_unique<jsi::Function>(
        rt.global().getPropertyAsFunction(rt, "__exact_storage_promise"));
    auto reflect = rt.global().getPropertyAsObject(rt, "Reflect");
    if (!reflect.getPropertyAsFunction(rt, "deleteProperty")
             .call(rt, rt.global(), jsi::String::createFromUtf8(rt, "__exact_storage_promise")).getBool())
      return fail(out, "storage initialization could not remove its promise getter", 1);
    if (rt.global().hasProperty(rt, "__exact_evaluation_threw")) {
      state->evaluation_threw = std::make_unique<jsi::Function>(
          rt.global().getPropertyAsFunction(rt, "__exact_evaluation_threw"));
      if (!reflect.getPropertyAsFunction(rt, "deleteProperty")
               .call(rt, rt.global(), jsi::String::createFromUtf8(rt, "__exact_evaluation_threw")).getBool())
        return fail(out, "the prelude's evaluation report could not be removed", 1);
    }
    state->adapter->capture_intrinsics();
    // Hermes' young generation is one heap segment that keeps every page it
    // has touched, so its footprint is the furthest point allocation reaches
    // between two collections. The runtime and prelude allocate about
    // 0.5 MB (much of the runtime's own in the old generation), the freeze's
    // guard and harden.js about 0.45 MB each (Adapter::harden collects
    // between them), nearly all of it garbage, and an app's first screens
    // often as much again: collecting between the steps lets each reuse the
    // pages of the one before, so boot touches about as much young
    // generation as its largest step. A collection takes 0.15 to 0.3 ms here
    // (iPhone simulator).
    state->rt->instrumentation().collectGarbage("bootstrap");
    ibex2::jsi_adapter::CompiledScript script{"harden", harden, harden_len};
    state->adapter->harden(script);
    // Hardening locks every own property on globalThis as non-writable and
    // non-configurable, so the prelude's entrypoints are immutable from here on.
    static constexpr const char *kCachedNames[] = {
        "__exact_call",
        "__exact_settle",
        "__exact_fulfill",
        "__exact_turn",
        "__exact_overlay",
        "__exact_message",
        "__exact_forget",
        "__exact_let_go",
        "__exact_background",
        "__exact_ready",
        "__exact_more",
        "__exact_timer",
        "__exact_yielded",
        "__exact_draw",
        "__exact_retire",
        "__exact_foreign_steps",
        "__exact_calls_open",
        "__exact_call_id",
        "__exact_sequence_advanced",
    };
    state->cached_fns.clear();
    state->cached_fns.reserve(sizeof(kCachedNames) / sizeof(kCachedNames[0]));
    auto global = rt.global();
    for (const char *name : kCachedNames) {
      if (global.hasProperty(rt, name)) {
        jsi::Value v = global.getProperty(rt, name);
        if (v.isObject() && v.getObject(rt).isFunction(rt)) {
          state->cached_fns.push_back(
              {name, std::strlen(name),
               std::make_unique<jsi::Function>(v.getObject(rt).getFunction(rt))});
        }
      }
    }
    collect_garbage(state, "hardened");
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// Read the head's native identity before any settlement can retire it.
int exact_js_storage_image_task(void *h, uint64_t *id, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  auto &rt = *state->rt;
  try {
    auto promise = state->storage_promise->call(rt);
    *id = state->adapter->image_task_id(rt, promise);
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// Settle one native storage promise; the caller decides when to checkpoint.
int exact_js_deliver_storage_one(void *h, bool *delivered, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  try {
    *delivered = state->adapter && state->adapter->deliver_one();
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// `exact[name]` rendered as text: a string as is, a number or bool by
// `toString`, `undefined` as the empty string (`out` set, status 0).
int exact_js_string(void *h, const char *name, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  jsi::Runtime &rt = *state->rt;
  try {
    jsi::Value exact = rt.global().getProperty(rt, "exact");
    if (!exact.isObject()) return fail(out, "the module defines no `exact`", 1);
    jsi::Value v = exact.getObject(rt).getProperty(rt, name);
    if (v.isUndefined() || v.isNull()) return fail(out, "", 0);
    return fail(out, v.toString(rt).utf8(rt), 0);
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// `globalThis[name](a, b, c)` with three UTF-8 strings, including any embedded NULs.
// On success (status 0), streams the returned string directly into the caller's
// buffer via `reserve_out` and `write_chunk`, then releases JSI roots before GC.
int exact_js_call(void *h, const char *name, size_t name_len,
                  const uint8_t *a, size_t a_len,
                  const uint8_t *b, size_t b_len,
                  const uint8_t *c, size_t c_len,
                  void *out_ctx, ReserveFn reserve_out, ChunkFn write_chunk,
                  char **err_out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, err_out);
  clear_captures(state);
  jsi::Runtime &rt = *state->rt;
  try {
    bool returned_undefined = false;
    {
      auto make_arg = [&](const uint8_t *p, size_t len) -> jsi::Value {
        if (len == 0 && state->empty_str) return jsi::Value(rt, *state->empty_str);
        return make_js_string(rt, p, len);
      };
      jsi::Value result = [&]() -> jsi::Value {
        if (jsi::Function *cached = find_cached_fn(state, name, name_len)) {
          return cached->call(rt, make_arg(a, a_len), make_arg(b, b_len), make_arg(c, c_len));
        }
        std::string key(name, name_len);
        jsi::Function fn = rt.global().getPropertyAsFunction(rt, key.c_str());
        return fn.call(rt, make_arg(a, a_len), make_arg(b, b_len), make_arg(c, c_len));
      }();
      if (result.isUndefined()) {
        returned_undefined = true;
      } else if (!result.isString()) {
        clear_captures(state);
        return fail(err_out, result.isObject() && result.getObject(rt).hasProperty(rt, "then")
                             ? "returned a promise"
                             : "did not return a string",
                    3);
      } else {
        jsi::String str = result.getString(rt);
        size_t len = rt.length(str);
        if (len > 0) {
          reserve_out(out_ctx, len);
          rt.getStringData(str, out_ctx, write_chunk);
        }
      }
    }
    if (returned_undefined) {
      clear_captures(state);
      return 0;
    }
    // A captured string (64 Ki characters or more) whose answer outlived a
    // collection may be old generation now, promoted while its answer was
    // pending, and once sent it is garbage that no later collection frees
    // while the module is idle (euxy's QR path: 376 KB). The prelude owes a
    // full collection for it on the reply and re-stamps pending answers'
    // epochs afterward so replies alternating with new answers do not cascade.
    // A string made and sent with no collection between, as a frame's answer
    // is, waits for collect_if_due.
    if (state->collect_owed) {
      state->collect_owed = false;
      collect_garbage(state, "owed after a large reply");
    } else {
      collect_if_due(state);
    }
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, err_out);
#endif
  } catch (const jsi::JSError &e) {
    clear_captures(state);
    return fail(err_out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    clear_captures(state);
    return fail(err_out, e.what(), 2);
  }
}

// Borrowed until the next call/clear; Rust copies/decodes before returning.
size_t exact_js_capture_count(void *h) {
  return static_cast<State *>(h)->captures.size();
}
bool exact_js_capture(void *h, size_t index, const char **path, size_t *path_len,
                      const uint16_t **value, size_t *value_len) {
  const auto &captures = static_cast<State *>(h)->captures;
  if (index >= captures.size()) return false;
  const auto &capture = captures[index];
  *path = capture.path.data(); *path_len = capture.path.size();
  *value = reinterpret_cast<const uint16_t *>(capture.value.data());
  *value_len = capture.value.size();
  return true;
}
void exact_js_clear_captures(void *h) { clear_captures(static_cast<State *>(h)); }

// Stop the running execution, or the next to start, from any thread (LLP
// 1048.000 D10): Hermes raises an uncatchable timeout at the next async break
// check, which bytecode compiled with -emit-async-break-check has in every
// loop and function. The caller keeps the runtime alive through this call.
void exact_js_interrupt(void *h) {
  auto *state = static_cast<State *>(h);
  if (!state->oom) state->rt->asyncTriggerTimeout();
}

// Run every queued microtask: the continuations of resolved fetches.
int exact_js_drain(void *h, char **out) {
  auto *state = static_cast<State *>(h);
  if (state->oom) return out_of_memory(state, out);
  try {
    state->rt->drainMicrotasks();
    return 0;
#ifdef EXACT_JS_OOM
  } catch (const ::hermes::vm::JSOutOfMemoryError &) {
    return out_of_memory(state, out);
#endif
  } catch (const jsi::JSError &e) {
    return fail(out, e.getMessage(), 1);
  } catch (const std::exception &e) {
    return fail(out, e.what(), 2);
  }
}

// Borrow each record and its method for the synchronous callback, keeping
// NULs and line endings.
void exact_js_take_log(void *h, void *ctx,
                       void (*record)(void *, const uint8_t *, size_t, const uint8_t *, size_t)) {
  auto *state = static_cast<State *>(h);
  for (const auto &[method, line] : state->log) {
    record(ctx, reinterpret_cast<const uint8_t *>(method.data()), method.size(),
           reinterpret_cast<const uint8_t *>(line.data()), line.size());
  }
  state->log.clear();
}

bool exact_js_out_of_memory(void *h) { return static_cast<State *>(h)->oom; }

#if defined(__linux__) && !defined(__ANDROID__)
void exact_js_pin_locale() {
  UErrorCode status = U_ZERO_ERROR;
  uloc_setDefault("en_US", &status);
}
#endif

void exact_js_free(char *p) { std::free(p); }

void exact_js_destroy(void *h) {
  auto *state = static_cast<State *>(h);
  if (state->adapter) state->adapter->detach();
  delete state;
}

}  // extern "C"
