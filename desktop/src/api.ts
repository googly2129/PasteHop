import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Phone = { id: string; name: string; connected: boolean };

export type Status = {
  phones: Phone[];
  hotkey: string;
  hotkey_ok: boolean;
  widget_visible: boolean;
  autostart: boolean;
  firewall_open: boolean;
};

export type SendPhase =
  | "start"
  | "sent"
  | "waiting"
  | "delivered"
  | "empty"
  | "too-long"
  | "unpaired";

export const getStatus = () => invoke<Status>("get_status");
export const sendClipboard = () => invoke<void>("send_clipboard");
export const openPanel = () => invoke<void>("open_panel");
export const beginPairing = () => invoke<{ svg: string; seconds: number }>("begin_pairing");
export const endPairing = () => invoke<void>("end_pairing");
export const removePhone = (id: string) => invoke<void>("remove_phone", { id });
export const setHotkey = (keys: string) => invoke<void>("set_hotkey", { keys });
export const setWidgetVisible = (visible: boolean) => invoke<void>("set_widget_visible", { visible });
export const setAutostart = (on: boolean) => invoke<void>("set_autostart", { on });
export const openFirewall = () => invoke<void>("open_firewall");

export const onStatus = (use: (s: Status) => void) => listen<Status>("status", (e) => use(e.payload));
export const onSend = (use: (p: SendPhase) => void) => listen<SendPhase>("send", (e) => use(e.payload));
export const onPaired = (use: () => void) => listen("paired", use);

export function byId<T extends Element = HTMLElement>(id: string): T {
  const found = document.querySelector<T>(`#${id}`);
  if (!found) throw new Error(`Missing #${id}`);
  return found;
}
