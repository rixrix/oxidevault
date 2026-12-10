// Chrome serializes this function for execution in the extension's isolated world. Keep its
// helpers inside it. Only node references and a nonce survive between the probe and the fill.
export function visitLoginForm(step, nonce, expectedOrigin, login) {
  const cancelled = "cancelled_before_write";
  const key = Symbol.for("dev.oxidevault.pendingLogin");
  if (
    window !== window.top ||
    location.protocol !== "https:" ||
    document.visibilityState !== "visible" ||
    location.origin !== expectedOrigin
  ) {
    return cancelled;
  }

  function writable(input) {
    return (
      input.isConnected &&
      input.getClientRects().length > 0 &&
      !input.matches(":disabled, [readonly]") &&
      !input.closest("[inert], [hidden]") &&
      getComputedStyle(input).visibility === "visible"
    );
  }

  function candidate(form) {
    const action = new URL(form.action);
    if (action.origin !== expectedOrigin || action.username || action.password)
      return null;
    const controls = Array.from(form.elements);
    // Alternate submit destinations, including same-origin overrides, are ambiguous in v1.
    if (controls.some((node) => node.hasAttribute("formaction"))) return null;
    const inputs = controls.filter(
      (node) => node instanceof HTMLInputElement && writable(node),
    );
    const passwords = inputs.filter((node) => node.type === "password");
    if (
      passwords.length !== 1 ||
      inputs.some((node) =>
        node.autocomplete
          .split(/\s+/)
          .some((token) => ["new-password", "one-time-code"].includes(token)),
      )
    )
      return null;
    const usernames = inputs.filter((node) =>
      ["email", "text"].includes(node.type),
    );
    if (usernames.length !== 1) return null;
    return {
      form,
      username: usernames[0],
      password: passwords[0],
      action: action.href,
    };
  }

  const forms = Array.from(document.forms, candidate).filter(Boolean);
  const current = forms.length === 1 ? forms[0] : null;
  if (step === "prepare") {
    delete globalThis[key];
    if (!current) return cancelled;
    globalThis[key] = { nonce, ...current };
    setTimeout(() => {
      if (globalThis[key]?.nonce === nonce) delete globalThis[key];
    }, 125_000);
    return { action: current.action };
  }
  const saved = globalThis[key];
  if (!saved || saved.nonce !== nonce) return cancelled;
  if (step === "fill") delete globalThis[key];
  if (
    !current ||
    saved.form !== current.form ||
    saved.username !== current.username ||
    saved.password !== current.password ||
    saved.action !== current.action
  )
    return cancelled;
  if (step === "check") return "ready";
  if (
    step !== "fill" ||
    typeof login?.username !== "string" ||
    typeof login.password !== "string"
  )
    return cancelled;

  // Set both fields before notifying the page. A page can read filled fields and handle
  // input events. It has custody at the first write, even if a later step fails.
  try {
    current.username.value = login.username;
    current.password.value = login.password;
    for (const node of [current.username, current.password]) {
      node.dispatchEvent(new Event("input", { bubbles: true }));
      node.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return "filled";
  } catch {
    return "unknown";
  }
}
