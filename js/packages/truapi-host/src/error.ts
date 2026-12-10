/** Coerce an unknown thrown value into a human-readable message string. */
export function errorMessage(err: unknown): string {
  if (
    err &&
    typeof err === "object" &&
    "inner" in err &&
    err.inner &&
    typeof err.inner === "object" &&
    "reason" in err.inner &&
    typeof err.inner.reason === "string"
  )
    return err.inner.reason;
  if (err instanceof Error) return err.message;
  if (typeof err === "string") return err;
  return JSON.stringify(err) ?? String(err);
}

/** Preserve an ordinary error or expose a generated error's human-readable reason. */
export function toError(err: unknown): Error {
  const message = errorMessage(err);
  return err instanceof Error && err.message === message
    ? err
    : new Error(message, { cause: err });
}

/** Observer failures are reported without interrupting core dispatch. */
export function notifyHost(callback: () => void): void {
  try {
    callback();
  } catch (error) {
    console.error(error);
  }
}
