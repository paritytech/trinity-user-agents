// Included before the translated guest, whose every function compares its
// nesting depth with WASM_RT_MAX_CALL_STACK_DEPTH. Making that limit a call
// lets the sandbox keep the deepest nesting a worker reached.

#ifndef TRUAPI_WORKER_SANDBOX_CALL_DEPTH_H
#define TRUAPI_WORKER_SANDBOX_CALL_DEPTH_H

#include <stdint.h>

// One worker runs on one thread for its whole life.
extern _Thread_local uint32_t truapi_worker_sandbox_deepest_call;

static inline uint32_t truapi_worker_sandbox_call_limit(uint32_t depth) {
  if (depth > truapi_worker_sandbox_deepest_call) {
    truapi_worker_sandbox_deepest_call = depth;
  }
  return TRUAPI_WORKER_SANDBOX_MAX_CALL_DEPTH;
}

#define WASM_RT_MAX_CALL_STACK_DEPTH truapi_worker_sandbox_call_limit(wasm_rt_call_stack_depth)

#endif
