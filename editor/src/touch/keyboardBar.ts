// Whether the shell draws its own formatting bar above the keyboard (the iPhone; see formatBar.ts). The editor's
// floating formatting toolbar then stays hidden: it would open over the system's edit menu and under the finger, and
// the bar above the keyboard has the same actions.
let native = false;

export function nativeFormatBar(): boolean {
  return native;
}

export function setNativeFormatBar(on: boolean): void {
  native = on;
}
