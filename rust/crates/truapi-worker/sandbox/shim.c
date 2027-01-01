// The host side of the translated worker guest: its imports, and its exports
// wrapped so a trap returns a code and never leaves this file.
//
// Every address the guest passes is checked against its memory here, so the
// Rust callbacks receive only ranges that lie inside it.

#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "call_depth.h"
#include "guest.h"
#include "wasm-rt-exceptions.h"
#include "wasm-rt-impl.h"

#define WASI_ERRNO_BADF 8

// `Trap::from_code` in sandbox.rs names these by number.
_Static_assert(WASM_RT_TRAP_NONE == 0, "trap numbering");
_Static_assert(WASM_RT_TRAP_OOB == 1, "trap numbering");
_Static_assert(WASM_RT_TRAP_UNREACHABLE == 5, "trap numbering");
_Static_assert(WASM_RT_TRAP_EXHAUSTION == 10, "trap numbering");

// wasm2c passes each import the instance of the module it comes from. Both
// import modules are this struct.
struct w2c_host {
  void* context;
  w2c_guest* guest;
};

typedef struct {
  w2c_guest guest;
  struct w2c_host host;
} sandbox;

void truapi_worker_sandbox_send_frame(void* context, const uint8_t* frame, size_t len);
uint32_t truapi_worker_sandbox_module_len(void* context, const uint8_t* name, size_t len);
void truapi_worker_sandbox_module_read(void* context, uint8_t* into, size_t len);
void truapi_worker_sandbox_set_timer(void* context, uint32_t id, double delay_ms);
void truapi_worker_sandbox_clear_timer(void* context, uint32_t id);
double truapi_worker_sandbox_now_ms(void* context);
void truapi_worker_sandbox_fill_random(void* context, uint8_t* bytes, size_t len);
void truapi_worker_sandbox_log(void* context, uint32_t level, const uint8_t* message, size_t len);
void truapi_worker_sandbox_entry_failed(void* context, const uint8_t* message, size_t len);
uint32_t truapi_worker_sandbox_should_interrupt(void* context);
void truapi_worker_sandbox_start_error(void* context, const uint8_t* message, size_t len);
void truapi_worker_sandbox_start_request(void* context, uint32_t id, const uint8_t* request, size_t len);

// The `len` bytes at `address` in the guest's memory, or a trap if they are not all inside it.
static uint8_t* range(struct w2c_host* host, uint32_t address, uint32_t len) {
  wasm_rt_memory_t* memory = w2c_guest_memory(host->guest);
  if ((uint64_t)address + len > memory->size) {
    wasm_rt_trap(WASM_RT_TRAP_OOB);
  }
  return memory->data + address;
}

void w2c_host_send_frame(struct w2c_host* host, uint32_t frame, uint32_t len) {
  truapi_worker_sandbox_send_frame(host->context, range(host, frame, len), len);
}

uint32_t w2c_host_module_len(struct w2c_host* host, uint32_t name, uint32_t len) {
  return truapi_worker_sandbox_module_len(host->context, range(host, name, len), len);
}

void w2c_host_module_read(struct w2c_host* host, uint32_t into, uint32_t len) {
  truapi_worker_sandbox_module_read(host->context, range(host, into, len), len);
}

void w2c_host_set_timer(struct w2c_host* host, uint32_t id, double delay_ms) {
  truapi_worker_sandbox_set_timer(host->context, id, delay_ms);
}

void w2c_host_clear_timer(struct w2c_host* host, uint32_t id) {
  truapi_worker_sandbox_clear_timer(host->context, id);
}

double w2c_host_now_ms(struct w2c_host* host) {
  return truapi_worker_sandbox_now_ms(host->context);
}

void w2c_host_fill_random(struct w2c_host* host, uint32_t bytes, uint32_t len) {
  truapi_worker_sandbox_fill_random(host->context, range(host, bytes, len), len);
}

void w2c_host_log(struct w2c_host* host, uint32_t level, uint32_t message, uint32_t len) {
  truapi_worker_sandbox_log(host->context, level, range(host, message, len), len);
}

void w2c_host_entry_failed(struct w2c_host* host, uint32_t message, uint32_t len) {
  truapi_worker_sandbox_entry_failed(host->context, range(host, message, len), len);
}

uint32_t w2c_host_should_interrupt(struct w2c_host* host) {
  return truapi_worker_sandbox_should_interrupt(host->context);
}

void w2c_host_start_error(struct w2c_host* host, uint32_t message, uint32_t len) {
  truapi_worker_sandbox_start_error(host->context, range(host, message, len), len);
}

uint32_t w2c_host_utc_offset_seconds(struct w2c_host* host, uint64_t time) {
  (void)host;
  int64_t asked = (int64_t)time;
  // The guest counts time in 64 bits. Where this C library counts in 32, a time past
  // what it can hold takes the offset of the nearest one it can.
  if (sizeof(time_t) == 4) {
    asked = asked < INT32_MIN ? INT32_MIN : asked > INT32_MAX ? INT32_MAX : asked;
  }
  time_t seconds = (time_t)asked;
  struct tm local;
  if (localtime_r(&seconds, &local) == NULL) {
    return 0;
  }
  return (uint32_t)(int32_t)local.tm_gmtoff;
}

void w2c_host_start_request(struct w2c_host* host, uint32_t id, uint32_t request, uint32_t len) {
  truapi_worker_sandbox_start_request(host->context, id, range(host, request, len), len);
}

// What the guest's C library asks of WASI. It has a clock and random bytes, and
// no files, arguments or environment.

static struct w2c_host* wasi(struct w2c_wasi__snapshot__preview1* instance) {
  return (struct w2c_host*)instance;
}

uint32_t w2c_wasi__snapshot__preview1_clock_time_get(struct w2c_wasi__snapshot__preview1* instance,
                                                     uint32_t clock,
                                                     uint64_t precision,
                                                     uint32_t result) {
  (void)precision;
  struct timespec now;
  clock_gettime(clock == 0 ? CLOCK_REALTIME : CLOCK_MONOTONIC, &now);
  uint64_t nanoseconds = (uint64_t)now.tv_sec * 1000000000u + (uint64_t)now.tv_nsec;
  memcpy(range(wasi(instance), result, sizeof nanoseconds), &nanoseconds, sizeof nanoseconds);
  return 0;
}

uint32_t w2c_wasi__snapshot__preview1_random_get(struct w2c_wasi__snapshot__preview1* instance,
                                                 uint32_t bytes,
                                                 uint32_t len) {
  struct w2c_host* host = wasi(instance);
  truapi_worker_sandbox_fill_random(host->context, range(host, bytes, len), len);
  return 0;
}

uint32_t w2c_wasi__snapshot__preview1_environ_sizes_get(struct w2c_wasi__snapshot__preview1* instance,
                                                        uint32_t count,
                                                        uint32_t size) {
  memset(range(wasi(instance), count, 4), 0, 4);
  memset(range(wasi(instance), size, 4), 0, 4);
  return 0;
}

uint32_t w2c_wasi__snapshot__preview1_environ_get(struct w2c_wasi__snapshot__preview1* instance,
                                                  uint32_t environ,
                                                  uint32_t buffer) {
  (void)instance, (void)environ, (void)buffer;
  return 0;
}

uint32_t w2c_wasi__snapshot__preview1_fd_close(struct w2c_wasi__snapshot__preview1* instance, uint32_t fd) {
  (void)instance, (void)fd;
  return WASI_ERRNO_BADF;
}

uint32_t w2c_wasi__snapshot__preview1_fd_fdstat_get(struct w2c_wasi__snapshot__preview1* instance,
                                                    uint32_t fd,
                                                    uint32_t result) {
  (void)instance, (void)fd, (void)result;
  return WASI_ERRNO_BADF;
}

uint32_t w2c_wasi__snapshot__preview1_fd_prestat_get(struct w2c_wasi__snapshot__preview1* instance,
                                                     uint32_t fd,
                                                     uint32_t result) {
  (void)instance, (void)fd, (void)result;
  return WASI_ERRNO_BADF;
}

uint32_t w2c_wasi__snapshot__preview1_fd_prestat_dir_name(struct w2c_wasi__snapshot__preview1* instance,
                                                          uint32_t fd,
                                                          uint32_t path,
                                                          uint32_t len) {
  (void)instance, (void)fd, (void)path, (void)len;
  return WASI_ERRNO_BADF;
}

uint32_t w2c_wasi__snapshot__preview1_fd_seek(struct w2c_wasi__snapshot__preview1* instance,
                                              uint32_t fd,
                                              uint64_t offset,
                                              uint32_t whence,
                                              uint32_t result) {
  (void)instance, (void)fd, (void)offset, (void)whence, (void)result;
  return WASI_ERRNO_BADF;
}

uint32_t w2c_wasi__snapshot__preview1_fd_write(struct w2c_wasi__snapshot__preview1* instance,
                                               uint32_t fd,
                                               uint32_t vectors,
                                               uint32_t count,
                                               uint32_t written) {
  (void)instance, (void)fd, (void)vectors, (void)count, (void)written;
  return WASI_ERRNO_BADF;
}

void w2c_wasi__snapshot__preview1_proc_exit(struct w2c_wasi__snapshot__preview1* instance, uint32_t code) {
  (void)instance, (void)code;
  wasm_rt_trap(WASM_RT_TRAP_UNREACHABLE);
}

// The exports. Each returns the trap that ended the call, or WASM_RT_TRAP_NONE.

// Mark the trap target unset, so a trap raised outside an export aborts and
// does not jump into a frame that has returned.
static uint32_t leave(wasm_rt_trap_t trap) {
  g_wasm_rt_jmp_buf.initialized = false;
  return trap;
}

void truapi_worker_sandbox_init(void) {
  wasm_rt_init();
}

// Instantiate the module for a guest whose memory may grow to `max_pages`.
// Returns NULL if instantiating trapped.
sandbox* truapi_worker_sandbox_new(void* context, uint64_t max_pages) {
  sandbox* instance = calloc(1, sizeof(sandbox));
  if (instance == NULL) {
    return NULL;
  }
  instance->host.context = context;
  instance->host.guest = &instance->guest;
  if (wasm_rt_impl_try() != WASM_RT_TRAP_NONE) {
    leave(WASM_RT_TRAP_NONE);
    wasm2c_guest_free(&instance->guest);
    free(instance);
    return NULL;
  }
  wasm2c_guest_instantiate(&instance->guest, &instance->host,
                           (struct w2c_wasi__snapshot__preview1*)&instance->host);
  w2c_guest_memory(&instance->guest)->max_pages = max_pages;
  truapi_worker_sandbox_deepest_call = 0;
  leave(WASM_RT_TRAP_NONE);
  return instance;
}

_Thread_local uint32_t truapi_worker_sandbox_deepest_call;

// The most bytes the guest's memory has had, which is what it has now: a wasm
// memory never shrinks.
uint64_t truapi_worker_sandbox_memory_bytes(sandbox* instance) {
  return w2c_guest_memory(&instance->guest)->size;
}

// The deepest the guest's calls have nested on this thread.
uint32_t truapi_worker_sandbox_deepest_call_depth(void) {
  return truapi_worker_sandbox_deepest_call;
}

uint32_t truapi_worker_sandbox_max_call_depth(void) {
  return TRUAPI_WORKER_SANDBOX_MAX_CALL_DEPTH;
}

void truapi_worker_sandbox_free(sandbox* instance) {
  wasm2c_guest_free(&instance->guest);
  free(instance);
}

// Copy `len` bytes into a buffer the guest allocates, and return its address.
static uint32_t copy_in(sandbox* instance, const uint8_t* bytes, uint32_t len) {
  uint32_t address = w2c_guest_guest_alloc(&instance->guest, len);
  memcpy(range(&instance->host, address, len), bytes, len);
  return address;
}

uint32_t truapi_worker_sandbox_start(sandbox* instance,
                                     uint32_t heap_bytes,
                                     uint32_t stack_bytes,
                                     uint32_t hour12,
                                     const uint8_t* entry,
                                     uint32_t len,
                                     const uint8_t* time_zone,
                                     uint32_t time_zone_len,
                                     uint32_t* outcome) {
  wasm_rt_trap_t trap = wasm_rt_impl_try();
  if (trap != WASM_RT_TRAP_NONE) {
    return leave(trap);
  }
  uint32_t address = copy_in(instance, entry, len);
  uint32_t zone_address = copy_in(instance, time_zone, time_zone_len);
  *outcome = w2c_guest_guest_start(&instance->guest, heap_bytes, stack_bytes, hour12, address, len,
                                   zone_address, time_zone_len);
  return leave(WASM_RT_TRAP_NONE);
}

uint32_t truapi_worker_sandbox_deliver(sandbox* instance, const uint8_t* frame, uint32_t len) {
  wasm_rt_trap_t trap = wasm_rt_impl_try();
  if (trap != WASM_RT_TRAP_NONE) {
    return leave(trap);
  }
  w2c_guest_guest_deliver(&instance->guest, copy_in(instance, frame, len), len);
  return leave(WASM_RT_TRAP_NONE);
}

uint32_t truapi_worker_sandbox_fire_timer(sandbox* instance, uint32_t id) {
  wasm_rt_trap_t trap = wasm_rt_impl_try();
  if (trap != WASM_RT_TRAP_NONE) {
    return leave(trap);
  }
  w2c_guest_guest_fire_timer(&instance->guest, id);
  return leave(WASM_RT_TRAP_NONE);
}

uint32_t truapi_worker_sandbox_complete_request(sandbox* instance,
                                                uint32_t id,
                                                const uint8_t* outcome,
                                                uint32_t len) {
  wasm_rt_trap_t trap = wasm_rt_impl_try();
  if (trap != WASM_RT_TRAP_NONE) {
    return leave(trap);
  }
  w2c_guest_guest_complete_request(&instance->guest, id, copy_in(instance, outcome, len), len);
  return leave(WASM_RT_TRAP_NONE);
}
