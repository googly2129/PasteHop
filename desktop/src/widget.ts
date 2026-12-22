import { getCurrentWindow } from "@tauri-apps/api/window";
import { byId, getStatus, onSend, onStatus, openPanel, sendClipboard, type SendPhase, type Status } from "./api";

const pill = byId<HTMLButtonElement>("pill");
const slip = byId<SVGElement>("slip");
const label = byId("label");
const phone = byId<SVGElement>("phone");
const screen = byId<SVGElement>("screen");
const tick = byId<SVGElement>("tick");

const EASE = "cubic-bezier(0.45, 0, 0.2, 1)";
const calm = matchMedia("(prefers-reduced-motion: reduce)");

let idleText = "Send to phone";
let busy = false;
let resetTimer: number | undefined;

function setLabel(text: string) {
  if (label.textContent === text) return;
  label.textContent = text;
  if (calm.matches) return;
  label.animate(
    [
      { opacity: 0, transform: "translateY(5px)", filter: "blur(3px)" },
      { opacity: 1, transform: "none", filter: "blur(0)" },
    ],
    { duration: 260, easing: EASE },
  );
}

/** The slip leans back, then travels one arc into the phone. */
function hop() {
  const from = slip.getBoundingClientRect();
  const to = phone.getBoundingClientRect();
  const distance = to.left + to.width / 2 - (from.left + from.width / 2);
  const frames: Keyframe[] = [{ transform: "none", offset: 0, easing: "ease-out" }];
  const leanUntil = 0.22;
  const steps = 14;
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const eased = t * t * (3 - 2 * t);
    const x = -3 + (distance + 3) * eased;
    const y = -13 * 4 * eased * (1 - eased);
    const speed = 6 * t * (1 - t);
    frames.push({
      offset: leanUntil + (1 - leanUntil) * t,
      transform: `translate(${x}px, ${y}px) rotate(${-10 + 18 * eased}deg) scale(${1 - 0.5 * eased})`,
      filter: `blur(${(speed * 0.7).toFixed(2)}px)`,
      opacity: t === 1 ? 0 : 1,
    });
  }
  if (calm.matches) {
    slip.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, fill: "forwards" });
    screen.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, fill: "forwards" });
    return;
  }
  slip.animate(frames, { duration: 600, fill: "forwards" });
  // The label ducks under the slip as it passes.
  label.animate(
    [
      { opacity: 1, transform: "none" },
      { opacity: 0, transform: "translateY(9px)" },
    ],
    { duration: 220, delay: 90, easing: EASE, fill: "forwards" },
  );
  screen.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, delay: 540, fill: "forwards" });
  // The phone takes the weight after the slip lands, then settles.
  phone.animate(
    [
      { transform: "none" },
      { transform: "translateX(1.5px) rotate(5deg)", offset: 0.3 },
      { transform: "translateX(-0.5px) rotate(-2deg)", offset: 0.65 },
      { transform: "none" },
    ],
    { duration: 460, delay: 540, easing: "ease-in-out" },
  );
}

function clearMotion() {
  for (const part of [slip, label, screen, tick]) {
    for (const a of part.getAnimations()) a.cancel();
  }
}

/** A fresh slip slides up into its place. */
function newSlip() {
  if (calm.matches) return;
  slip.animate(
    [
      { transform: "translateY(16px)", opacity: 0 },
      { transform: "none", opacity: 1 },
    ],
    { duration: 380, easing: EASE },
  );
}

function rest(after: number) {
  clearTimeout(resetTimer);
  resetTimer = window.setTimeout(() => {
    const flown = slip.getAnimations().length > 0;
    clearMotion();
    if (flown) newSlip();
    busy = false;
    setLabel(idleText);
  }, after);
}

function show(phase: SendPhase) {
  clearTimeout(resetTimer);
  busy = true;
  switch (phase) {
    case "start":
      clearMotion();
      hop();
      // If the phone is slow to answer, say so instead of leaving a gap.
      resetTimer = window.setTimeout(() => {
        clearLabelMotion();
        setLabel("Sending");
      }, 900);
      break;
    case "sent":
      landed();
      break;
    case "delivered":
      clearMotion();
      hop();
      resetTimer = window.setTimeout(landed, 640);
      break;
    case "waiting":
      clearMotion();
      newSlip();
      setLabel("Waiting for phone");
      // Matches the two minutes the PC holds the text for.
      resetTimer = window.setTimeout(() => {
        setLabel("Not delivered");
        rest(3000);
      }, 120_000);
      break;
    case "empty":
      setLabel("No text copied");
      rest(1800);
      break;
    case "too-long":
      setLabel("Too long to send");
      rest(2200);
      break;
    case "unpaired":
      setLabel("Pair a phone first");
      rest(2200);
      break;
  }
}

function clearLabelMotion() {
  for (const a of label.getAnimations()) a.cancel();
}

function landed() {
  clearLabelMotion();
  setLabel("Sent");
  tick.animate([{ strokeDashoffset: 12 }, { strokeDashoffset: 0 }], {
    duration: calm.matches ? 0 : 260,
    easing: EASE,
    fill: "forwards",
  });
  rest(1700);
}

function apply(status: Status) {
  const link = !status.phones.length ? "none" : status.phones.some((p) => p.connected) ? "on" : "away";
  pill.dataset.link = link;
  idleText = { none: "Pair a phone", on: "Send to phone", away: "Phone is away" }[link];
  pill.title =
    link === "none"
      ? "Click to pair a phone"
      : `Click to send what you copied${status.hotkey_ok ? `, or press ${status.hotkey}` : ""}. Right-click for settings.`;
  if (!busy) setLabel(idleText);
}

// A press that moves drags the button; one that stays put sends.
let pressedAt: { x: number; y: number } | null = null;
let dragged = false;

pill.addEventListener("pointerdown", (e) => {
  if (e.button !== 0) return;
  pressedAt = { x: e.screenX, y: e.screenY };
  dragged = false;
});
addEventListener("pointermove", (e) => {
  if (!pressedAt || !(e.buttons & 1)) return;
  if (Math.hypot(e.screenX - pressedAt.x, e.screenY - pressedAt.y) > 4) {
    pressedAt = null;
    dragged = true;
    void getCurrentWindow().startDragging();
  }
});
addEventListener("pointerup", () => (pressedAt = null));
pill.addEventListener("click", () => {
  if (dragged) {
    dragged = false;
    return;
  }
  void (pill.dataset.link === "none" ? openPanel() : sendClipboard());
});
addEventListener("contextmenu", (e) => {
  e.preventDefault();
  void openPanel();
});

void onSend(show);
void onStatus(apply);
void getStatus().then(apply);
