import {
  beginPairing,
  byId,
  endPairing,
  getStatus,
  onPaired,
  onStatus,
  openFirewall,
  removePhone,
  setAutostart,
  setHotkey,
  setWidgetVisible,
  type Phone,
  type Status,
} from "./api";

const blocked = byId("blocked");
const blockedText = byId("blocked-text");
const allow = byId<HTMLButtonElement>("allow");
const sameWifi = byId("same-wifi");
const pairing = byId("pairing");
const phones = byId("phones");
const settings = byId("settings");
const qr = byId("qr");
const list = byId("list");
const cancel = byId<HTMLButtonElement>("cancel");
const hotkey = byId<HTMLButtonElement>("hotkey");
const note = byId("hotkey-note");
const showWidget = byId<HTMLInputElement>("show-widget");
const autostart = byId<HTMLInputElement>("autostart");

let status: Status | undefined;
let adding = false;
let listening = false;
let codeShown = false;
let renewTimer: number | undefined;

async function showCode() {
  codeShown = true;
  const code = await beginPairing();
  qr.innerHTML = code.svg;
  clearTimeout(renewTimer);
  renewTimer = window.setTimeout(showCode, (code.seconds - 10) * 1000);
}

function hideCode() {
  if (!codeShown) return;
  codeShown = false;
  clearTimeout(renewTimer);
  qr.replaceChildren();
  void endPairing();
}

function phoneRow(phone: Phone) {
  const row = document.createElement("li");
  row.classList.toggle("on", phone.connected);
  const who = document.createElement("div");
  who.className = "who";
  const name = document.createElement("b");
  name.textContent = phone.name;
  const state = document.createElement("small");
  state.textContent = phone.connected ? "Connected" : "Not connected";
  who.append(name, state);

  const remove = document.createElement("button");
  remove.type = "button";
  remove.className = "quiet";
  remove.textContent = "Remove";
  remove.setAttribute("aria-label", `Remove ${phone.name}`);
  // Removing means pairing again, so the first click only asks.
  remove.addEventListener("click", () => {
    if (remove.dataset.sure) {
      void removePhone(phone.id);
      return;
    }
    remove.dataset.sure = "yes";
    remove.textContent = "Yes, remove";
    remove.setAttribute("aria-label", `Yes, remove ${phone.name}`);
    setTimeout(() => {
      delete remove.dataset.sure;
      remove.textContent = "Remove";
      remove.setAttribute("aria-label", `Remove ${phone.name}`);
    }, 4000);
  });
  row.append(document.createElement("i"), who, remove);
  return row;
}

function prettyKeys(keys: string) {
  return keys.replace("Super", "Win").split("+").join(" + ");
}

function render() {
  if (!status) return;
  const none = status.phones.length === 0;
  const showPairing = none || adding;
  pairing.hidden = !showPairing;
  phones.hidden = showPairing;
  cancel.hidden = none;
  settings.hidden = showPairing;
  if (showPairing && !codeShown) void showCode();
  if (!showPairing) hideCode();

  // A connected phone proves the way is clear, whatever the rules say.
  blocked.hidden = status.firewall_open || status.phones.some((p) => p.connected);
  sameWifi.textContent = blocked.hidden
    ? "Both need to be on the same router. The PC can use a cable."
    : "Allow phones first, then scan. Both need to be on the same router, and the PC can use a cable.";

  list.replaceChildren(...status.phones.map(phoneRow));
  showWidget.checked = status.widget_visible;
  autostart.checked = status.autostart;
  if (!listening) {
    hotkey.textContent = prettyKeys(status.hotkey);
    if (!status.hotkey_ok) say("Another app is using this shortcut. Click it to pick a new one.");
  }
}

function say(text: string) {
  note.textContent = text;
  note.hidden = !text;
}

function stopListening() {
  listening = false;
  hotkey.classList.remove("listening");
  render();
}

hotkey.addEventListener("click", () => {
  listening = true;
  hotkey.classList.add("listening");
  hotkey.textContent = "Press new keys";
  say("Hold Ctrl or Alt and press a letter, number or F key. Esc cancels.");
});
hotkey.addEventListener("blur", () => {
  if (listening) {
    say("");
    stopListening();
  }
});
addEventListener("keydown", async (e) => {
  if (!listening) return;
  e.preventDefault();
  if (e.key === "Escape") {
    say("");
    stopListening();
    return;
  }
  const key = /^(?:Key([A-Z])|Digit(\d)|(F\d{1,2}))$/.exec(e.code);
  const name = key?.[1] ?? key?.[2] ?? key?.[3];
  if (!name || !(e.ctrlKey || e.altKey || e.metaKey)) return;
  const keys = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", name]
    .filter(Boolean)
    .join("+");
  try {
    await setHotkey(keys);
    say("");
  } catch (problem) {
    say(String(problem));
  }
  stopListening();
});

showWidget.addEventListener("change", () => void setWidgetVisible(showWidget.checked));
autostart.addEventListener("change", () => void setAutostart(autostart.checked));
byId("add").addEventListener("click", () => {
  adding = true;
  render();
});
cancel.addEventListener("click", () => {
  adding = false;
  render();
});

allow.addEventListener("click", async () => {
  allow.disabled = true;
  try {
    await openFirewall();
  } catch (problem) {
    blockedText.textContent = String(problem);
  }
  allow.disabled = false;
});

/** The firewall can change outside the app, so look again when the window is used. */
async function refresh() {
  status = await getStatus();
  render();
}
addEventListener("focus", () => void refresh());

void onPaired(() => {
  adding = false;
  render();
});
void onStatus((s) => {
  status = s;
  render();
});
void refresh();
