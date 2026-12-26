import { window } from '@kit.ArkUI';
import { pasteboard, BusinessError } from '@kit.BasicServicesKit';
import { hidebug } from '@kit.PerformanceAnalysisKit';
import { NativeBridge } from './Bridge';

function describe(e: Object): string {
  const error = e as BusinessError;
  if (error !== undefined && error !== null && error.message !== undefined && error.message.length > 0) {
    return error.message;
  }
  return JSON.stringify(e);
}

// Window-level duties of the ArkTS half: system-bar colours, safe-area insets, clipboard, the
// app's memory budget for the shell, and whether the shell is taking back presses.
export class SystemHost {
  static win: window.Window | undefined = undefined;
  static takesBack: boolean = false;

  static attachWindow(win: window.Window): void {
    SystemHost.win = win;
    // Let the XComponent and the app's own ground run under the status/navigation bars; the
    // shell keeps its interface clear of them using the avoid-area insets reported below.
    try {
      win.setWindowLayoutFullScreen(true).then(() => {
        SystemHost.refreshInsets();
      }).catch((e: Object) => {
        console.warn(`rustgis: couldn't draw under the system bars: ${describe(e as Object)}`);
      });
    } catch (e) {
      console.warn(`rustgis: couldn't draw under the system bars: ${describe(e as Object)}`);
    }
    try {
      win.on('avoidAreaChange', (options: window.AvoidAreaOptions) => {
        SystemHost.refreshInsets();
      });
    } catch (e) {
      console.warn(`rustgis: couldn't watch the safe areas: ${describe(e as Object)}`);
    }
    SystemHost.refreshInsets();
  }

  static refreshInsets(): void {
    const win = SystemHost.win;
    if (win === undefined) {
      NativeBridge.setInsets(0, 0, 0, 0, 0, false);
      return;
    }
    try {
      const system = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_SYSTEM);
      const cutout = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_CUTOUT);
      const indicator = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR);
      const keyboard = win.getWindowAvoidArea(window.AvoidAreaType.TYPE_KEYBOARD);
      const left = Math.max(system.leftRect.width, cutout.leftRect.width);
      const top = Math.max(system.topRect.height, cutout.topRect.height);
      const right = Math.max(system.rightRect.width, cutout.rightRect.width);
      const bottom = Math.max(system.bottomRect.height, indicator.bottomRect.height);
      const keyboardHeight = keyboard.bottomRect.height;
      NativeBridge.setInsets(Math.round(left), Math.round(top), Math.round(right), Math.round(bottom), Math.round(keyboardHeight), true);
    } catch (e) {
      NativeBridge.setInsets(0, 0, 0, 0, 0, false);
    }
  }

  static setBarsLight(light: boolean): string {
    const win = SystemHost.win;
    if (win === undefined) {
      return 'ok';
    }
    const colour = light ? '#000000' : '#FFFFFF';
    const properties: window.SystemBarProperties = {
      statusBarContentColor: colour,
      navigationBarContentColor: colour,
    };
    win.setWindowSystemBarProperties(properties).catch((e: Object) => {
      console.warn(`rustgis: couldn't set the system bar colours: ${describe(e as Object)}`);
    });
    return 'ok';
  }

  static copyText(text: string): string {
    try {
      const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
      pasteboard.getSystemPasteboard().setDataSync(data);
      return 'ok';
    } catch (e) {
      return `err\t${describe(e as Object)}`;
    }
  }

  static setTakesBack(takes: boolean): string {
    SystemHost.takesBack = takes;
    return 'ok';
  }

  // Hands the shell this app's memory ceiling and what is still free beneath it. The numbers are
  // in KB from hidebug; setMemory in the bridge takes bytes. Without them the shell falls back to
  // its fixed allowance and says so.
  static refreshMemory(): void {
    try {
      const limit = hidebug.getAppMemoryLimit();
      const totalKb = Number(limit.rssLimit);
      const usedKb = Number(hidebug.getPss());
      if (Number.isFinite(totalKb) && totalKb > 0) {
        const availableKb = Math.max(0, totalKb - (Number.isFinite(usedKb) ? usedKb : 0));
        NativeBridge.setMemory(totalKb * 1024, availableKb * 1024);
      } else {
        NativeBridge.setMemory(0, 0);
      }
    } catch (e) {
      NativeBridge.setMemory(0, 0);
    }
  }
}