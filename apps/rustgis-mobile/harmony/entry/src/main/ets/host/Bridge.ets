import entry from 'libentry.so';

// A typed face over libentry.so (src/main/cpp/harmony_bridge.cpp).
export class NativeBridge {
  static setHandler(handler: (op: string, arg: string) => string): void {
    entry.setHandler(handler);
  }

  static start(filesDir: string, cacheDir: string): void {
    entry.start(filesDir, cacheDir);
  }

  // Whether the device is a computer (HarmonyOS PC / 2in1): the shell then draws the desktop
  // interface (title area, ribbon, docked panes, status bar) instead of the touch interface.
  // Called before start().
  static setDesktop(desktop: boolean): void {
    try {
      entry.setDesktop(desktop);
    } catch (e) {
      console.error(`rustgis: couldn't report the device type: ${JSON.stringify(e)}`);
    }
  }

  static pushEvent(line: string): void {
    try {
      entry.pushEvent(line);
    } catch (e) {
      console.error(`rustgis: couldn't push an event: ${JSON.stringify(e)}`);
    }
  }

  static setBusy(busy: boolean, picking: boolean): void {
    try {
      entry.setBusy(busy, picking);
    } catch (e) {
      console.error(`rustgis: couldn't report busy: ${JSON.stringify(e)}`);
    }
  }

  static setInsets(left: number, top: number, right: number, bottom: number, keyboard: number, known: boolean): void {
    try {
      entry.setInsets(left, top, right, bottom, keyboard, known);
    } catch (e) {
      console.error(`rustgis: couldn't report insets: ${JSON.stringify(e)}`);
    }
  }

  static pressBack(): void {
    try {
      entry.pressBack();
    } catch (e) {
      console.error(`rustgis: couldn't report the back press: ${JSON.stringify(e)}`);
    }
  }

  static setMemory(total: number, available: number): void {
    try {
      entry.setMemory(total, available);
    } catch (e) {
      console.error(`rustgis: couldn't report memory: ${JSON.stringify(e)}`);
    }
  }

  // --- The XComponent's surface and touches (see Index.ets and harmony_bridge.cpp) ---

  static setDensity(density: number): void {
    try {
      entry.setDensity(density);
    } catch (e) {
      console.error(`rustgis: couldn't report the screen density: ${JSON.stringify(e)}`);
    }
  }

  static surfaceCreated(surfaceId: string, width: number, height: number): boolean {
    try {
      return entry.surfaceCreated(surfaceId, width, height) === true;
    } catch (e) {
      console.error(`rustgis: couldn't attach the XComponent surface: ${JSON.stringify(e)}`);
      return false;
    }
  }

  static surfaceChanged(width: number, height: number): void {
    try {
      entry.surfaceChanged(width, height);
    } catch (e) {
      console.error(`rustgis: couldn't resize the XComponent surface: ${JSON.stringify(e)}`);
    }
  }

  static surfaceDestroyed(): void {
    try {
      entry.surfaceDestroyed();
    } catch (e) {
      console.error(`rustgis: couldn't detach the XComponent surface: ${JSON.stringify(e)}`);
    }
  }

  static touch(x: number, y: number, id: number, phase: number): void {
    try {
      entry.touch(x, y, id, phase);
    } catch (e) {
      console.error(`rustgis: couldn't forward a touch: ${JSON.stringify(e)}`);
    }
  }

  // --- Mouse and wheel/scroll axes (HarmonyOS PC / 2in1) ---

  static mouse(x: number, y: number, phase: number): void {
    try {
      entry.mouse(x, y, phase);
    } catch (e) {
      console.error(`rustgis: couldn't forward a mouse event: ${JSON.stringify(e)}`);
    }
  }

  static wheel(x: number, y: number, dx: number, dy: number): void {
    try {
      entry.wheel(x, y, dx, dy);
    } catch (e) {
      console.error(`rustgis: couldn't forward a wheel event: ${JSON.stringify(e)}`);
    }
  }

  // A mouse button press or release: button 1 left, 2 right, 3 middle; modifier bits as in key().
  static mouseButton(x: number, y: number, button: number, pressed: boolean, modifiers: number): void {
    try {
      entry.mouseButton(x, y, button, pressed, modifiers);
    } catch (e) {
      console.error(`rustgis: couldn't forward a mouse button: ${JSON.stringify(e)}`);
    }
  }

  // A hardware key from the PC keyboard: HarmonyOS key code, the key's Unicode value (0 when
  // none), pressed true on down, and modifier bits (1 Ctrl, 2 Shift, 4 Alt, 8 Meta).
  static key(keyCode: number, unicode: number, pressed: boolean, modifiers: number): void {
    try {
      entry.key(keyCode, unicode, pressed, modifiers);
    } catch (e) {
      console.error(`rustgis: couldn't forward a key event: ${JSON.stringify(e)}`);
    }
  }

  // The ability is being destroyed: let the Rust render thread save its recovery copy/prefs.
  static exit(): void {
    try {
      entry.exit();
    } catch (e) {
      console.error(`rustgis: couldn't tell Rust the app is exiting: ${JSON.stringify(e)}`);
    }
  }
}