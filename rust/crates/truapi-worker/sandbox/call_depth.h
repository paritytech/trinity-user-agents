// Included before the translated guest, whose every function compares its
// nesting depth with WASM_RT_MAX_CALL_STACK_DEPTH. Making that limit a call
// lets the sandbox keep the deepest nesting a worker reached.

#ifndef TRUAPI_WORKER_SANDBOX_CALL_DEPTH_H
#define TRUAPI_WORKER_SANDBOX_CALL_DEPTH_H

#include <stdint.h>

extern _Thread_local uint32_t wasm_rt_call_stack_depth;

// One worker runs on one thread for its whole life.
extern _Thread_local uint32_t truapi_worker_sandbox_deepest_call;

// The translated guest calls this in the comparison that also increments the
// depth, so it may read the depth from before the increment. The peak is then
// one less than the true one.
static inline uint32_t truapi_worker_sandbox_call_limit(void) {
  if (wasm_rt_call_stack_depth > truapi_worker_sandbox_deepest_call) {
    truapi_worker_sandbox_deepest_call = wasm_rt_call_stack_depth;
  }
  return TRUAPI_WORKER_SANDBOX_MAX_CALL_DEPTH;
}

#define WASM_RT_MAX_CALL_STACK_DEPTH truapi_worker_sandbox_call_limit()

#endif
