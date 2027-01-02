// @see docs/specs/430-browser-fill/spec.md [FR-3] [FR-4] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-FORM]
// The browser serialises this function and runs it in the extension's isolated world of one
// document. It must stay self-contained: no imports, and every helper declared inside it.
// Keep identity and field metadata between the probe and fill. Never retain values.

import type { FillFields } from "./protocol";

export type FormStep = "prepare" | "check" | "fill";
export interface FormLogin {
  username?: string;
  password?: string;
}
export type FormReply =
  | { action: string; fields: FillFields }
  | "ready"
  | "filled"
  | "cancelled_before_write"
  | "unknown";

// @see docs/specs/430-browser-fill/spec.md [FR-3] [FR-4] [NFR-2]
// @see docs/specs/430-browser-fill/design.md [DES-FORM]
export function visitLoginForm(
  step: FormStep,
  nonce: string,
  expectedOrigin: string,
  login: FormLogin | null,
): FormReply {
  interface Candidate {
    form: HTMLFormElement | null;
    fields: FillFields;
    username?: HTMLInputElement;
    password?: HTMLInputElement;
    action: string;
  }
  type Saved = Candidate & { nonce: string };
  const cancelled = "cancelled_before_write";
  const key = Symbol.for("dev.oxidevault.pendingLogin");
  const store = globalThis as unknown as Record<symbol, Saved | undefined>;
  if (
    window !== window.top ||
    location.protocol !== "https:" ||
    document.visibilityState !== "visible" ||
    location.origin !== expectedOrigin
  ) {
    return cancelled;
  }

  function writable(input: HTMLInputElement): boolean {
    return (
      input.isConnected &&
      input.getClientRects().length > 0 &&
      !input.matches(":disabled, [readonly]") &&
      !input.closest("[inert], [hidden]") &&
      getComputedStyle(input).visibility === "visible"
    );
  }

  // `form.elements` leaves out an image button, and a control outside the form can claim
  // it through its `form` attribute. Neither may submit anywhere but the form's own
  // action. Every read goes through a prototype, so the page cannot substitute a value.
  function overridden(form: HTMLFormElement, action: URL): boolean {
    const attribute = (node: Element, name: string): string | null =>
      Element.prototype.getAttribute.call(node, name);
    const base = Object.getOwnPropertyDescriptor(Node.prototype, "baseURI")!.get!.call(
      document,
    ) as string;
    const own = (node: Element): boolean => {
      try {
        const target = new URL(attribute(node, "formaction") ?? "", base);
        return (
          target.origin === action.origin &&
          target.pathname === action.pathname &&
          !target.username &&
          !target.password
        );
      } catch {
        return false;
      }
    };
    const inside = Array.from(
      Element.prototype.querySelectorAll.call(form, "[formaction]"),
    );
    const id = attribute(form, "id");
    const outside = id
      ? Array.from(
          Document.prototype.querySelectorAll.call(
            document,
            "[formaction][form]",
          ),
        ).filter((node) => attribute(node, "form") === id)
      : [];
    return ![...inside, ...outside].every(own);
  }

  function candidate(form: HTMLFormElement): Candidate | null {
    // A control named "action" or "elements" shadows the form property of that name.
    // Read through the prototype so the page cannot substitute either value.
    const own = (name: "action" | "elements"): unknown =>
      Object.getOwnPropertyDescriptor(
        HTMLFormElement.prototype,
        name,
      )!.get!.call(form);
    // An action the URL parser refuses names no destination to compare. That form is
    // not a candidate, and the other forms of the page are still looked at.
    let action: URL;
    try {
      action = new URL(own("action") as string);
    } catch {
      return null;
    }
    if (action.origin !== expectedOrigin || action.username || action.password)
      return null;
    const controls = Array.from(own("elements") as HTMLFormControlsCollection);
    // Alternate submit destinations, including same-origin overrides, are ambiguous in v1.
    if (controls.some((node) => node.hasAttribute("formaction"))) return null;
    if (overridden(form, action)) return null;
    return classify(form, controls, action.href);
  }

  function classify(form: HTMLFormElement | null, controls: Element[], action: string): Candidate | null {
    const allInputs = controls.filter((node): node is HTMLInputElement => node instanceof HTMLInputElement);
    // Include other input types such as numeric codes before narrowing to login fields.
    if (allInputs.some(node => node.hasAttribute("formaction") ||
      node.autocomplete.toLowerCase().split(/\s+/).some(token =>
        ["new-password", "one-time-code"].includes(token)))) return null;
    const inputs = allInputs.filter(node => ["email", "text", "password"].includes(node.type));
    // A hidden or disabled half of a login must not become a new single-field login.
    if (inputs.some(node => !writable(node))) return null;
    const passwords = inputs.filter(node => node.type === "password");
    const usernames = inputs.filter(node => node.type !== "password");
    if (passwords.length > 1 || usernames.length > 1 || !inputs.length) return null;
    const username = usernames[0];
    const password = passwords[0];
    const fields = username && password ? "both" : username ? "username" : "password";
    return { form, username, password, fields, action };
  }

  // An element named "forms" shadows document.forms, so read the list through the
  // prototype as well.
  const listed = Object.getOwnPropertyDescriptor(
    Document.prototype,
    "forms",
  )!.get!.call(document) as HTMLCollectionOf<HTMLFormElement>;
  const forms = Array.from(listed, candidate).filter(
    (found): found is Candidate => found !== null,
  );
  // URL.href always includes the slash after a host. The bare canonical origin
  // signals a script-handled login to the desktop without inventing a destination.
  const all = Array.from(Document.prototype.querySelectorAll.call(document, "input"));
  const loose = all.filter(node => node instanceof HTMLInputElement && !node.form &&
    ["email", "text", "password"].includes(node.type));
  if (loose.length) {
    const competing = all.some(node => node instanceof HTMLInputElement && node.form &&
      ["email", "text", "password"].includes(node.type));
    if (competing || Document.prototype.querySelectorAll.call(document, "[formaction]").length)
      return cancelled;
    const single = classify(null, all, expectedOrigin);
    if (!single) return cancelled;
    forms.push(single);
  }
  const current = forms.length === 1 ? forms[0] : undefined;
  if (step === "prepare") {
    delete store[key];
    if (!current) return cancelled;
    store[key] = { nonce, ...current };
    setTimeout(() => {
      if (store[key]?.nonce === nonce) delete store[key];
    }, 125_000);
    return { action: current.action, fields: current.fields };
  }
  const saved = store[key];
  if (!saved || saved.nonce !== nonce) return cancelled;
  if (step === "fill") delete store[key];
  if (
    !current ||
    saved.form !== current.form ||
    saved.username !== current.username ||
    saved.password !== current.password ||
    saved.action !== current.action
  )
    return cancelled;
  if (step === "check") return "ready";
  if (step !== "fill" || !login) return cancelled;
  const writes: [HTMLInputElement, string][] = [];
  for (const key of ["username", "password"] as const) {
    const field = current[key];
    const value = login[key];
    if (!field) {
      if (value !== undefined) return cancelled;
    } else {
      if (typeof value !== "string") return cancelled;
      writes.push([field, value]);
    }
  }
  // Set every approved field before notifying the page. Custody begins at the first write.
  try {
    for (const [node, value] of writes) node.value = value;
    for (const [node] of writes) {
      node.dispatchEvent(new Event("input", { bubbles: true }));
      node.dispatchEvent(new Event("change", { bubbles: true }));
    }
    return "filled";
  } catch {
    return "unknown";
  }
}
