const statuses = {
  idle: "Choose Fill this login to request one fill from your desktop vault.",
  unpaired: "In OxideVault, open Local access and choose Pair browser.",
  compare:
    "Compare this code with the one in OxideVault. Confirm only if they match.",
  pair_waiting: "Waiting for the desktop pairing window.",
  paired: "This browser profile is paired with OxideVault.",
  checking: "Checking the current page.",
  desktop_approval:
    "Choose a matching login and approve the fill in OxideVault.",
  finishing: "Completing the approved fill.",
  filled: "Login filled.",
  cancelled_before_write: "The page changed. Start a new fill.",
  document_changed: "The original login form changed. Start a new fill.",
  unknown:
    "The page may have received the login. Check it before trying again.",
  delivery_unknown:
    "Delivery could not be confirmed. Check the page before trying again.",
  no_form:
    "This page needs one visible login form with a username and password.",
  not_https: "Open an HTTPS login page and click OxideVault in its toolbar.",
  native_unavailable:
    "The browser helper is unavailable. Register or repair the browser connection in OxideVault.",
  unavailable: "Open OxideVault and enable Local access for this vault.",
  locked: "Unlock the vault in OxideVault, then try again.",
  disabled: "Enable Local access in OxideVault.",
  suspended: "Resume Local access in OxideVault.",
  expired: "The request expired. Start again.",
  denied: "The desktop declined the request.",
  busy: "Another request is in progress.",
  cancelled: "Request cancelled.",
  forgotten:
    "Pairing removed from this profile. Revoke the browser in OxideVault to disable its desktop enrollment.",
  storage_unavailable:
    "The browser could not access protected extension storage.",
  missing_binding: "The desktop found no eligible login for this site.",
  already_paired: "This browser profile is already paired.",
};
async function render(op) {
  const state = await chrome.runtime.sendMessage({ op });
  const phase = state.phase;
  const busy = [
    "compare",
    "checking",
    "desktop_approval",
    "finishing",
    "pair_waiting",
  ].includes(phase);
  document.querySelector("#status").textContent =
    statuses[phase === "idle" && !state.paired ? "unpaired" : phase] ||
    "OxideVault could not complete the request. Open the desktop to check Local access.";
  document.querySelector("#code").textContent =
    phase === "compare" ? state.code : "";
  for (const [id, show] of Object.entries({
    pair: !busy && !state.paired,
    fill: !busy && state.paired,
    confirm: phase === "compare",
    cancel: ["compare", "checking", "desktop_approval"].includes(phase),
    forget: !busy && state.paired,
  }))
    document.getElementById(id).hidden = !show;
}
for (const button of document.querySelectorAll("button")) {
  button.addEventListener("click", () => render(button.id).catch(disconnected));
}
function disconnected() {
  document.querySelector("#status").textContent =
    "The extension worker is unavailable. Reopen the toolbar action.";
}
void render("state").catch(disconnected);
setInterval(() => render("state").catch(disconnected), 400);
