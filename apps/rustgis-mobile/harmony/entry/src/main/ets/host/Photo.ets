import { camera, cameraPicker } from '@kit.CameraKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { AppContext } from './AppContext';
import { NativeBridge } from './Bridge';
import { Busy } from './Busy';
import { emit } from './Events';

function describe(e: Object): string {
  const error = e as BusinessError;
  if (error !== undefined && error !== null && error.message !== undefined && error.message.length > 0) {
    return error.message;
  }
  return JSON.stringify(e);
}

export class Photo {
  static take(): string {
    const ctx = AppContext.context;
    if (ctx === undefined) {
      return 'err\tthe application context isn\'t ready yet';
    }
    try {
      const profile: cameraPicker.PickerProfile = {
        cameraPosition: camera.CameraPosition.CAMERA_POSITION_BACK,
      };
      Busy.beginPicking();
      cameraPicker.pick(ctx, [cameraPicker.PickerMediaType.PHOTO], profile).then((result: cameraPicker.PickerResult) => {
        Busy.endPicking();
        if (result === undefined || result.resultCode !== 0 || result.resultUri === undefined || result.resultUri.length === 0) {
          emit('cancelled');
          return;
        }
        Photo.store(result.resultUri);
      }).catch((e: Object) => {
        Busy.endPicking();
        emit('cancelled');
      });
      return 'ok';
    } catch (e) {
      return `err\t${describe(e as Object)}`;
    }
  }

  private static store(uri: string): void {
    Busy.beginWork();
    try {
      const dir = `${AppContext.cacheDir}/photos`;
      fs.mkdirSync(dir, true);
      const name = `photo-${Date.now()}.jpg`;
      const path = `${dir}/${name}`;
      const src = fs.openSync(uri, fs.OpenMode.READ_ONLY);
      try {
        fs.copyFileSync(src.fd, path);
      } finally {
        fs.closeSync(src);
      }
      // The protocol is `photo\t<name>\t<path>`; the shell reads the file from the cache.
      NativeBridge.pushEvent(`photo\t${name}\t${path}`);
    } catch (e) {
      emit(`failed\t${describe(e as Object)}`);
    } finally {
      Busy.endWork();
    }
  }
}