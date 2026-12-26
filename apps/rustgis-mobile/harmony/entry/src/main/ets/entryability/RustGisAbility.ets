import { AbilityConstant, UIAbility, Want } from '@kit.AbilityKit';
import { window } from '@kit.ArkUI';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { AppContext } from '../host/AppContext';
import { NativeBridge } from '../host/Bridge';
import { SystemHost } from '../host/SystemHost';

const DOMAIN: number = 0xD001;
const TAG: string = 'RustGIS';

export default class RustGisAbility extends UIAbility {
  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    AppContext.context = this.context;
    AppContext.filesDir = this.context.filesDir;
    AppContext.cacheDir = this.context.cacheDir;
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    windowStage.loadContent('pages/Index', (err) => {
      if (err !== undefined && err !== null && err.code !== undefined && err.code !== 0) {
        hilog.error(DOMAIN, TAG, 'loadContent failed: %{public}s', JSON.stringify(err));
      }
    });
  }

  onForeground(): void {
    SystemHost.refreshMemory();
    if (SystemHost.win !== undefined) {
      SystemHost.refreshInsets();
    }
  }

  onBackPressed(): boolean {
    if (SystemHost.takesBack) {
      NativeBridge.pressBack();
      return true;
    }
    return false;
  }

  onDestroy(): void {
    NativeBridge.exit();
  }
}