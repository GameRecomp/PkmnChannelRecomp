// SPDX-License-Identifier: MIT
// A key by its place, as the program takes it (rc_platform::Key, USB's number): from a KeyboardEvent.code.
const usb = {};
'abcdefghijklmnopqrstuvwxyz'.split('').forEach((c, i) => { usb[`Key${c.toUpperCase()}`] = 4 + i; });
'1234567890'.split('').forEach((c, i) => { usb[`Digit${c}`] = 30 + i; });
for (let i = 1; i <= 12; i += 1) usb[`F${i}`] = 57 + i;
'1234567890'.split('').forEach((c, i) => { usb[`Numpad${c}`] = 89 + i; });
Object.assign(usb, {
  Enter: 40, Escape: 41, Backspace: 42, Tab: 43, Space: 44, Minus: 45, Equal: 46,
  BracketLeft: 47, BracketRight: 48, Backslash: 49, Semicolon: 51, Quote: 52, Backquote: 53,
  Comma: 54, Period: 55, Slash: 56, CapsLock: 57, PrintScreen: 70, ScrollLock: 71, Pause: 72,
  Insert: 73, Home: 74, PageUp: 75, Delete: 76, End: 77, PageDown: 78,
  ArrowRight: 79, ArrowLeft: 80, ArrowDown: 81, ArrowUp: 82, NumLock: 83,
  NumpadDivide: 84, NumpadMultiply: 85, NumpadSubtract: 86, NumpadAdd: 87, NumpadEnter: 88,
  NumpadDecimal: 99, IntlBackslash: 100, ContextMenu: 101,
  ControlLeft: 224, ShiftLeft: 225, AltLeft: 226, MetaLeft: 227,
  ControlRight: 228, ShiftRight: 229, AltRight: 230, MetaRight: 231,
});

export const KEYS = usb;

/* The modifiers as rc_event takes them. */
export const modifiers = (e) => (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
