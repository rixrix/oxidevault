// @see docs/specs/430-browser-fill/spec.md [FR-2] [FR-5] [NFR-1]
// @see docs/specs/430-browser-fill/design.md [DES-GESTURE]
import { browser } from "wxt/browser";
import { ENTRIES } from "../../lib/messages";

const states = document.getElementById("states")!;
for (const entry of new Set(Object.values(ENTRIES))) {
  const details = document.createElement("details");
  const heading = document.createElement("summary");
  heading.textContent = entry.heading;
  const help = document.createElement("p");
  help.textContent = entry.explanation + " " + entry.hint;
  details.append(heading, help);
  states.append(details);
}

const bindings = await browser.commands.getAll();
for (const [name, label] of [["_execute_action", "Open popup"], ["fill", "Fill this login"]] as const) {
  const item = document.createElement("li");
  const shortcut = bindings.find(command => command.name === name)?.shortcut;
  item.textContent = label + " · " + (shortcut || "Unassigned");
  document.getElementById("commands")!.append(item);
}
