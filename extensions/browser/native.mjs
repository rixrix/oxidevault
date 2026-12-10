const HOST = "dev.oxidevault.browser";
const NATIVE_ERRORS = new Set([
  "unpaired",
  "wrong_capability",
  "busy",
  "locked",
  "disabled",
  "suspended",
  "missing_binding",
  "denied",
  "cancelled",
  "expired",
  "unavailable",
  "delivery_unknown",
]);

export function openHost(connect = () => chrome.runtime.connectNative(HOST)) {
  const port = connect();
  let closed = false;
  let pending;

  function end(reason) {
    closed = true;
    if (pending) {
      clearTimeout(pending.timer);
      pending.reject(new Error(reason));
      pending = undefined;
    }
  }

  port.onDisconnect.addListener(() => {
    // Reading lastError acknowledges a browser-generated error. Do not show native diagnostics.
    void chrome.runtime.lastError;
    end("native_unavailable");
  });
  port.onMessage.addListener((reply) => {
    if (
      !pending ||
      reply?.v !== 1 ||
      reply.id !== pending.id ||
      typeof reply.ok !== "boolean" ||
      (reply.ok &&
        (!reply.result ||
          typeof reply.result !== "object" ||
          Array.isArray(reply.result)))
    ) {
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
        new Error(NATIVE_ERRORS.has(reply.code) ? reply.code : "native_error"),
      );
  });
  return {
    request(op, fields = {}) {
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
        pending = { resolve, reject, id, timer };
        try {
          port.postMessage({ ...fields, v: 1, id, op });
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
