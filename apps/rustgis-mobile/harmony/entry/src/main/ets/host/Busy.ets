import { NativeBridge } from './Bridge';

// Counts the requests that leave the app for another one (file pickers, the camera) and the work
// it does right after (copying files). The shell pauses autosave while busy and refuses to open a
// second picker while one is already up; see Platform::busy / Platform::picking.
export class Busy {
  private static working: number = 0;
  private static choosing: number = 0;

  private static sync(): void {
    NativeBridge.setBusy(Busy.working > 0, Busy.choosing > 0);
  }

  static beginPicking(): void {
    Busy.working += 1;
    Busy.choosing += 1;
    Busy.sync();
  }

  static endPicking(): void {
    Busy.working = Math.max(0, Busy.working - 1);
    Busy.choosing = Math.max(0, Busy.choosing - 1);
    Busy.sync();
  }

  static beginWork(): void {
    Busy.working += 1;
    Busy.sync();
  }

  static endWork(): void {
    Busy.working = Math.max(0, Busy.working - 1);
    Busy.sync();
  }
}