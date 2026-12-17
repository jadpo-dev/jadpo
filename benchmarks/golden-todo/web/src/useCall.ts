import { useEffect, useState } from "react";
import type { Result } from "./api/index.js";

export type CallState<T, F> =
  | { status: "loading" }
  | { status: "done"; value: T }
  | { status: "failed"; failure: F };

/** Runs `call` now and whenever `deps` change, stopping the one before. */
export function useCall<T, F>(
  call: (signal: AbortSignal) => Promise<Result<T, F>>,
  deps: readonly unknown[],
): CallState<T, F> {
  const [state, setState] = useState<CallState<T, F>>({ status: "loading" });
  useEffect(() => {
    const controller = new AbortController();
    setState({ status: "loading" });
    void call(controller.signal).then((result) => {
      if (controller.signal.aborted) return;
      setState(result.ok ? { status: "done", value: result.value } : { status: "failed", failure: result.failure });
    });
    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
  return state;
}
