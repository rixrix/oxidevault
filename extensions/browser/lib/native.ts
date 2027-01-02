// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
import { browser } from "wxt/browser";
import {
  NATIVE_ERRORS,
  VERSION,
  parseReply,
  type Op,
  type Operations,
  type RequestEnvelope,
  type Results,
} from "./protocol";

export const HOST = "dev.oxidevault.browser";

/** The part of a native messaging port this module uses. */
export interface NativePort {
  onMessage: { addListener(listener: (message: unknown) => void): void };
  onDisconnect: { addListener(listener: () => void): void };
  postMessage(message: unknown): void;
  disconnect(): void;
}

export interface Host {
  request<K extends Op>(op: K, fields: Operations[K]): Promise<Results[K]>;
  close(): void;
}

interface Pending {
  id: string;
  timer: ReturnType<typeof setTimeout>;
  resolve(result: Record<string, unknown>): void;
  reject(error: Error): void;
}

// @see docs/specs/430-browser-fill/spec.md [FR-4] [FR-5] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-DELIVERY]
/** One native port carries one pending action. Requests on it are strictly sequential. */
export function openHost(
  connect: () => NativePort = () => browser.runtime.connectNative(HOST),
): Host {
  const port = connect();
  let closed = false;
  let pending: Pending | undefined;

  function end(reason: string): void {
    closed = true;
    if (pending) {
      clearTimeout(pending.timer);
      pending.reject(new Error(reason));
      pending = undefined;
    }
  }

  port.onDisconnect.addListener(() => {
    // Reading lastError acknowledges a browser-generated error. Do not show native diagnostics.
    void browser.runtime.lastError;
    end("native_unavailable");
  });
  port.onMessage.addListener((message) => {
    const reply = parseReply(message);
    if (!pending || !reply || reply.id !== pending.id) {
      end("invalid_response");
      port.disconnect();
      return;
    }
    const item = pending;
    pending = undefined;
    clearTimeout(item.timer);
    if (reply.ok) item.resolve(reply.result);
    else
      item.reject(
        new Error(
          typeof reply.code === "string" && NATIVE_ERRORS.has(reply.code)
            ? reply.code
            : "native_error",
        ),
      );
  });
  return {
    request<K extends Op>(op: K, fields: Operations[K]): Promise<Results[K]> {
      if (closed || pending)
        return Promise.reject(
          new Error(closed ? "native_unavailable" : "busy"),
        );
      return new Promise((resolve, reject) => {
        const id = crypto.randomUUID();
        const timer = setTimeout(() => {
          end("expired");
          port.disconnect();
        }, 125_000);
        pending = {
          id,
          timer,
          resolve: (result) => resolve(result as Results[K]),
          reject,
        };
        const envelope: RequestEnvelope<K> = { ...fields, v: VERSION, id, op };
        try {
          port.postMessage(envelope);
        } catch {
          end("native_unavailable");
        }
      });
    },
    close() {
      end("cancelled");
      port.disconnect();
    },
  };
}
