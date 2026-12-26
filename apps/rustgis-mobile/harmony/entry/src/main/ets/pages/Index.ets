import { display, window } from '@kit.ArkUI';
import { deviceInfo } from '@kit.BasicServicesKit';
import { AppContext } from '../host/AppContext';
import { NativeBridge } from '../host/Bridge';
import { dispatch } from '../host/Dispatch';
import { SystemHost } from '../host/SystemHost';
import { TextEntry, TextHost } from '../host/TextHost';

let started: boolean = false;

// XComponentController's surface callbacks are overridden in a subclass (ArkTS forbids assigning
// methods onto an object); the page sets the three handlers it wants to hear about.
class RustGisController extends XComponentController {
  onCreated?: (surfaceId: string) => void;
  onChanged?: (surfaceId: string, rect: SurfaceRect) => void;
  onDestroyed?: (surfaceId: string) => void;

  onSurfaceCreated(surfaceId: string): void {
    if (this.onCreated !== undefined) {
      this.onCreated(surfaceId);
    }
  }

  onSurfaceChanged(surfaceId: string, rect: SurfaceRect): void {
    if (this.onChanged !== undefined) {
      this.onChanged(surfaceId, rect);
    }
  }

  onSurfaceDestroyed(surfaceId: string): void {
    if (this.onDestroyed !== undefined) {
      this.onDestroyed(surfaceId);
    }
  }
}

@Entry
@Component
struct Index {
  @StorageProp('rustgis.text.entry') @Watch('onEntryChange') entryJson: string = '';
  @State value: string = '';
  @State showSplash: boolean = true;
  private memoryTimer: number = -1;
  private controller: RustGisController = new RustGisController();
  private surfaceAttached: boolean = false;
  // HarmonyOS PC / 2in1: the Rust shell draws the desktop interface (ribbon and docked panes).
  private desktopMode: boolean = false;
  // Last modifier bits seen (1 Ctrl, 2 Shift, 4 Alt, 8 Meta), sent with mouse buttons.
  private modifiers: number = 0;

  density(): number {
    try {
      const value = display.getDefaultDisplaySync().densityPixels;
      return value > 0 ? value : 1;
    } catch (e) {
      return 1;
    }
  }

  handleTouch(event: TouchEvent): void {
    // On HarmonyOS PC / 2in1 a mouse click also produces a Mouse-sourced TouchEvent alongside
    // onMouse; forwarding both would press the egui pointer twice. Mouse input goes through
    // handleMouse/handleAxis instead.
    if (event.source === SourceType.Mouse) {
      return;
    }
    if (event.changedTouches === undefined || event.changedTouches.length === 0) {
      return;
    }
    // Rust's bridge::Touch phase numbers: 0 down, 1 move, 2 up, 3 cancel.
    const phase: number = event.type === TouchType.Down ? 0 :
      event.type === TouchType.Move ? 1 :
      event.type === TouchType.Up ? 2 : 3;
    for (let i = 0; i < event.changedTouches.length; i++) {
      const touch = event.changedTouches[i];
      // TouchObject.x/y are in vp relative to the XComponent, the same unit egui's points use.
      NativeBridge.touch(touch.x, touch.y, touch.id, phase);
    }
  }

  // HarmonyOS PC / 2in1: mouse hover, presses/drags/releases (left, right and middle buttons)
  // and wheel scrolling. `NativeBridge.mouse` carries moves (phase 0) and `mouseButton` the
  // button changes, so the desktop interface gets right-click context menus too.
  handleMouse(event: MouseEvent): void {
    if (event.action === MouseAction.Move) {
      NativeBridge.mouse(event.x, event.y, 0);
      return;
    }
    if (event.action !== MouseAction.Press && event.action !== MouseAction.Release) {
      return;
    }
    const button: number = event.button === MouseButton.Left ? 1 :
      event.button === MouseButton.Right ? 2 :
      event.button === MouseButton.Middle ? 3 : 0;
    if (button === 0) {
      return;
    }
    NativeBridge.mouseButton(event.x, event.y, button, event.action === MouseAction.Press, this.modifiers);
  }

  // Hardware keyboard on HarmonyOS PC / 2in1 (the desktop interface's text fields and shortcuts).
  // Modifier bits: 1 Ctrl, 2 Shift, 4 Alt, 8 Meta.
  handleKey(event: KeyEvent): void {
    let ctrl: boolean = false;
    let shift: boolean = false;
    let alt: boolean = false;
    try {
      if (event.getModifierKeyState !== undefined) {
        ctrl = event.getModifierKeyState(['Ctrl']);
        shift = event.getModifierKeyState(['Shift']);
        alt = event.getModifierKeyState(['Alt']);
      }
    } catch (e) {
      // Older runtimes without getModifierKeyState: keys still reach Rust without modifiers.
    }
    const meta: boolean = event.metaKey === 1;
    this.modifiers = (ctrl ? 1 : 0) | (shift ? 2 : 0) | (alt ? 4 : 0) | (meta ? 8 : 0);
    if (event.type !== KeyType.Down && event.type !== KeyType.Up) {
      return;
    }
    const unicode: number = event.unicode !== undefined ? event.unicode : 0;
    NativeBridge.key(event.keyCode, unicode, event.type === KeyType.Down, this.modifiers);
  }

  handleAxis(event: AxisEvent): void {
    const vertical = event.getVerticalAxisValue();
    const horizontal = event.getHorizontalAxisValue();
    if (vertical === 0 && horizontal === 0) {
      return;
    }
    // Positive vertical axis = wheel/scroll down; Rust maps it to egui's negative scroll direction.
    NativeBridge.wheel(event.x, event.y, horizontal, vertical);
  }

  onEntryChange(): void {
    if (this.entryJson.length === 0) {
      this.value = '';
      return;
    }
    const entry = this.currentEntry();
    this.value = entry !== undefined && entry.value !== undefined ? entry.value : '';
  }

  currentEntry(): TextEntry | undefined {
    if (this.entryJson.length === 0) {
      return undefined;
    }
    try {
      return JSON.parse(this.entryJson) as TextEntry;
    } catch (e) {
      return undefined;
    }
  }

  entryId(): string {
    const entry = this.currentEntry();
    return entry !== undefined ? entry.id : '';
  }

  entryLabel(): string {
    const entry = this.currentEntry();
    return entry !== undefined && entry.label !== undefined && entry.label.length > 0 ? entry.label : '';
  }

  entryKind(): string {
    const entry = this.currentEntry();
    return entry !== undefined && entry.kind !== undefined ? entry.kind : 'word';
  }

  doneLabel(): string {
    const entry = this.currentEntry();
    return entry !== undefined && entry.done !== undefined && entry.done.length > 0 ? entry.done : 'Done';
  }

  aboutToAppear(): void {
    if (started || AppContext.context === undefined || AppContext.filesDir.length === 0) {
      return;
    }
    started = true;
    try {
      const type: string = deviceInfo.deviceType;
      this.desktopMode = type === '2in1' || type === 'pc' || type === 'desktop';
      console.info(`rustgis: deviceType=${type}, desktop=${this.desktopMode}`);
    } catch (e) {
      this.desktopMode = false;
    }
    NativeBridge.setDesktop(this.desktopMode);
    const handler = (op: string, arg: string): string => dispatch(op, arg);
    NativeBridge.setHandler(handler);
    NativeBridge.setDensity(this.density());
    // The XComponent's surface is rendered by Rust (wgpu on the OHNativeWindow). Its size is in
    // physical pixels; ArkTS reports it before Rust's host draws its first frame.
    this.controller.onCreated = (surfaceId: string): void => {
      console.info(`rustgis: XComponent surface created (${surfaceId})`);
    };
    this.controller.onChanged = (surfaceId: string, rect: SurfaceRect): void => {
      if (rect === undefined || rect.surfaceWidth <= 0 || rect.surfaceHeight <= 0) {
        return;
      }
      if (!this.surfaceAttached) {
        NativeBridge.setDensity(this.density());
        this.surfaceAttached = NativeBridge.surfaceCreated(surfaceId, rect.surfaceWidth, rect.surfaceHeight);
        if (this.surfaceAttached) {
          this.showSplash = false;
        }
      } else {
        NativeBridge.surfaceChanged(rect.surfaceWidth, rect.surfaceHeight);
      }
    };
    this.controller.onDestroyed = (surfaceId: string): void => {
      if (this.surfaceAttached) {
        this.surfaceAttached = false;
        // Blocks briefly until Rust's host has dropped its wgpu surface, then the native window.
        NativeBridge.surfaceDestroyed();
      }
    };
    SystemHost.refreshMemory();
    window.getLastWindow(AppContext.context).then((win: window.Window) => {
      SystemHost.attachWindow(win);
      if (this.desktopMode) {
        // The desktop interface's default size (1480 x 920 vp), in physical pixels, centred on
        // the screen above the dock: resizing alone grows the window from its old top-left
        // corner, which can push its right and bottom edges off a smaller display. A window
        // manager that doesn't allow resizing keeps the size the app started with.
        const density = this.density();
        const w: number = Math.round(1480 * density);
        const h: number = Math.round(920 * density);
        let screenW: number = w;
        let screenH: number = h + Math.round(160 * density);
        try {
          const info = display.getDefaultDisplaySync();
          screenW = info.width;
          screenH = info.height;
        } catch (e) {
          // Keep the fallback: the window manager clamps a size it can't fit.
        }
        win.resize(w, h).then(() => {
          const x: number = Math.max(0, Math.round((screenW - w) / 2));
          const y: number = Math.max(0, Math.round((screenH - h - Math.round(150 * density)) / 2));
          win.moveWindowTo(x, y).catch((e: Object) => {
            console.warn(`rustgis: couldn't centre the desktop window: ${JSON.stringify(e)}`);
          });
        }).catch((e: Object) => {
          console.warn(`rustgis: couldn't resize the desktop window: ${JSON.stringify(e)}`);
        });
      }
    }).catch((e: Object) => {
      console.warn(`rustgis: couldn't get the app window: ${JSON.stringify(e)}`);
    });
    this.memoryTimer = setInterval(() => {
      SystemHost.refreshMemory();
    }, 5000);
    NativeBridge.start(AppContext.filesDir, AppContext.cacheDir);
  }

  aboutToDisappear(): void {
    if (this.memoryTimer >= 0) {
      clearInterval(this.memoryTimer);
      this.memoryTimer = -1;
    }
  }

  @Builder
  TextBar() {
    Column({ space: 10 }) {
      if (this.entryLabel().length > 0) {
        Text(this.entryLabel())
          .fontSize(14)
          .fontColor('#57606A')
          .width('100%')
      }
      if (this.entryKind() === 'lines') {
        TextArea({ text: this.value, placeholder: this.entryLabel() })
          .defaultFocus(true)
          .fontSize(16)
          .height(120)
          .width('100%')
          .onChange((value: string) => {
            this.value = value;
            TextHost.typed(this.entryId(), value);
          })
      } else {
        TextInput({ text: this.value, placeholder: this.entryLabel() })
          .defaultFocus(true)
          .type(this.entryKind() === 'secret' ? InputType.Password :
            this.entryKind() === 'number' ? InputType.Number : InputType.Normal)
          .fontSize(16)
          .width('100%')
          .onChange((value: string) => {
            this.value = value;
            TextHost.typed(this.entryId(), value);
          })
      }
      Row() {
        Blank()
        Button(this.doneLabel())
          .fontSize(15)
          .onClick(() => {
            TextHost.close();
          })
      }
      .width('100%')
    }
    .padding(16)
    .width('100%')
    .backgroundColor('#FFFFFF')
    .borderRadius(16)
    .shadow({ radius: 16, color: '#26000000', offsetX: 0, offsetY: 4 })
    .margin({ left: 12, right: 12, bottom: 12 })
  }

  build() {
    Stack({ alignContent: Alignment.Bottom }) {
      // The native rendering surface: Rust's wgpu host draws egui into it.
      XComponent({ id: 'rustgis-surface', type: XComponentType.SURFACE, controller: this.controller })
        .width('100%')
        .height('100%')
        .focusable(true)
        .focusOnTouch(true)
        .defaultFocus(true)
        .onTouch((event: TouchEvent): void => {
          this.handleTouch(event);
        })
        .onMouse((event: MouseEvent): void => {
          this.handleMouse(event);
        })
        .onAxisEvent((event: AxisEvent): void => {
          this.handleAxis(event);
        })
        .onKeyEvent((event: KeyEvent): void => {
          this.handleKey(event);
        })

      if (this.showSplash) {
        Column({ space: 14 }) {
          Image($r('app.media.startIcon'))
            .width(120)
            .height(120)
            .objectFit(ImageFit.Contain)
          Text('RustGIS')
            .fontSize(26)
            .fontWeight(FontWeight.Medium)
            .fontColor('#1F2328')
          Text('Starting…')
            .fontSize(14)
            .fontColor('#8C959F')
        }
        .width('100%')
        .height('100%')
        .justifyContent(FlexAlign.Center)
        .backgroundColor('#F4F2EC')
      }

      if (this.entryJson.length > 0) {
        this.TextBar()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor('#000000')
  }
}