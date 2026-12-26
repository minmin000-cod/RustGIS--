import { abilityAccessCtrl, common, Permissions, wantAgent, WantAgent } from '@kit.AbilityKit';
import { geoLocationManager } from '@kit.LocationKit';
import { backgroundTaskManager } from '@kit.BackgroundTasksKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { AppContext } from './AppContext';
import { emit } from './Events';

const LOCATION_PERMISSIONS: Array<Permissions> = [
  'ohos.permission.APPROXIMATELY_LOCATION',
  'ohos.permission.LOCATION',
];

function describe(e: Object): string {
  const error = e as BusinessError;
  if (error !== undefined && error !== null && error.message !== undefined && error.message.length > 0) {
    return error.message;
  }
  return JSON.stringify(e);
}

function fail(why: string): void {
  emit(`failed\t${why}`);
  geoLocationManager.off('locationChange');
  Location.stopBackground();
  if (Location.locating) {
    Location.locating = false;
    emit('stopped');
  }
}

// Watches the device's position for the shell's location toggle and, when asked, keeps the process
// alive in the background while it does. Events follow crates/engine/src/platform.rs:
// `position\tlon\tlat\taccuracy\ttime_ms`, `stopped`, and `failed\t<why>` when it can't start.
export class Location {
  static locating: boolean = false;
  static background: boolean = false;
  static backgroundPending: boolean = false;
  private static listener: ((loc: geoLocationManager.Location) => void) | undefined = undefined;

  static start(): string {
    if (Location.locating) {
      return 'ok';
    }
    const ctx = AppContext.context;
    if (ctx === undefined) {
      return 'err\tthe application context isn\'t ready yet';
    }
    Location.locating = true;
    Location.subscribe(ctx);
    return 'ok';
  }

  private static async subscribe(ctx: common.UIAbilityContext): Promise<void> {
    try {
      const at = abilityAccessCtrl.createAtManager();
      const result = await at.requestPermissionsFromUser(ctx, LOCATION_PERMISSIONS);
      let granted = true;
      for (let i = 0; i < result.authResults.length; i++) {
        if (result.authResults[i] !== 0) {
          granted = false;
        }
      }
      if (!granted) {
        fail('Location permission was refused.');
        return;
      }
      if (!Location.locating) {
        return;
      }
      const request: geoLocationManager.ContinuousLocationRequest = {
        interval: 1,
        locationScenario: geoLocationManager.UserActivityScenario.NAVIGATION,
      };
      Location.listener = (loc: geoLocationManager.Location) => {
        if (!Location.locating) {
          return;
        }
        if (!Number.isFinite(loc.longitude) || !Number.isFinite(loc.latitude)) {
          return;
        }
        const accuracy = Number.isFinite(loc.accuracy) ? loc.accuracy : 0;
        const time = Number.isFinite(loc.timeStamp) ? Math.round(loc.timeStamp) : Date.now();
        emit(`position\t${loc.longitude}\t${loc.latitude}\t${accuracy}\t${time}`);
      };
      geoLocationManager.on('locationChange', request, Location.listener);
      geoLocationManager.on('locationError', (error: geoLocationManager.LocationError) => {
        if (Location.locating) {
          fail(`The position couldn't be read (error ${error}).`);
        }
      });
    } catch (e) {
      fail(describe(e as Object));
    }
  }

  static stop(): string {
    Location.locating = false;
    if (Location.listener !== undefined) {
      geoLocationManager.off('locationChange', Location.listener);
      Location.listener = undefined;
    } else {
      geoLocationManager.off('locationChange');
    }
    Location.stopBackground();
    emit('stopped');
    return 'ok';
  }

  static keepLocating(on: string): string {
    if (on === '1') {
      if (Location.background || Location.backgroundPending) {
        return 'ok';
      }
      const ctx = AppContext.context;
      if (ctx === undefined) {
        return 'err\tthe application context isn\'t ready yet';
      }
      Location.backgroundPending = true;
      Location.startBackground(ctx);
      return 'ok';
    }
    Location.stopBackground();
    return 'ok';
  }

  private static async startBackground(ctx: common.UIAbilityContext): Promise<void> {
    try {
      const info: wantAgent.WantAgentInfo = {
        wants: [
          {
            bundleName: ctx.abilityInfo.bundleName,
            abilityName: ctx.abilityInfo.name,
          },
        ],
        actionType: wantAgent.OperationType.START_ABILITY,
        requestCode: 0,
        wantAgentFlags: [wantAgent.WantAgentFlags.UPDATE_PRESENT_FLAG],
      };
      const agent: WantAgent = await wantAgent.getWantAgent(info);
      await backgroundTaskManager.startBackgroundRunning(ctx, backgroundTaskManager.BackgroundMode.LOCATION, agent);
      Location.backgroundPending = false;
      Location.background = true;
      if (!Location.locating) {
        Location.stopBackground();
      }
    } catch (e) {
      Location.backgroundPending = false;
      Location.background = false;
      if (Location.locating) {
        fail(`Background location couldn't start: ${describe(e as Object)}`);
      }
    }
  }

  static stopBackground(): void {
    if (!Location.background) {
      Location.backgroundPending = false;
      return;
    }
    Location.background = false;
    Location.backgroundPending = false;
    const ctx = AppContext.context;
    if (ctx === undefined) {
      return;
    }
    backgroundTaskManager.stopBackgroundRunning(ctx).catch((e: Object) => {
      console.warn(`rustgis: couldn't stop the background task: ${describe(e as Object)}`);
    });
  }
}