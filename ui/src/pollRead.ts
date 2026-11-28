import { api } from "./api";

// Each resource has its own retry clock and at most one outstanding request.
export function pollRead(
  path: string,
  receive: (value: any) => void,
  interval?: number,
  unavailable?: () => void,
) {
  let active = true,
    delay = 1000,
    timer: number,
    request: AbortController;
  async function read() {
    request = new AbortController();
    const timeout = window.setTimeout(() => request.abort(), 8000);
    try {
      const value = await api(path, "GET", undefined, request.signal);
      if (!active) return;
      receive(value);
      delay = 1000;
      if (interval) timer = window.setTimeout(read, interval);
    } catch {
      if (!active) return;
      unavailable?.();
      timer = window.setTimeout(read, delay);
      delay = Math.min(delay * 2, 5000);
    } finally {
      clearTimeout(timeout);
    }
  }
  void read();
  return () => {
    active = false;
    clearTimeout(timer);
    request.abort();
  };
}
