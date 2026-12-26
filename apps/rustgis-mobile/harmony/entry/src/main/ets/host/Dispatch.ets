import { Files } from './Files';
import { Location } from './Location';
import { Photo } from './Photo';
import { Secrets } from './Secrets';
import { SystemHost } from './SystemHost';
import { TextHost } from './TextHost';

// The one synchronous entry point `libentry.so` calls from the Rust thread (see
// src/harmony/bridge.rs for the request names). Every request answers at once with `ok`, `err\t…`,
// or the protocol line vaultanswer.rs reads; async results follow as events via `emit`.
export function dispatch(op: string, arg: string): string {
  try {
    switch (op) {
      case 'pick':
        return Files.pick(arg);
      case 'save':
        return Files.save(arg);
      case 'write_back':
        return Files.writeBack(arg);
      case 'photo':
        return Photo.take();
      case 'text':
        return TextHost.open(arg);
      case 'copy_text':
        return SystemHost.copyText(arg);
      case 'bars_light':
        return SystemHost.setBarsLight(arg === '1');
      case 'takes_back':
        return SystemHost.setTakesBack(arg === '1');
      case 'secret_load':
        return Secrets.load(arg);
      case 'secret_save':
        return Secrets.save(arg);
      case 'secret_delete':
        return Secrets.remove(arg);
      case 'locate':
        return arg === '1' ? Location.start() : Location.stop();
      case 'keep_locating':
        return Location.keepLocating(arg);
      default:
        return `err\tunknown request: ${op}`;
    }
  } catch (e) {
    return `err\t${JSON.stringify(e)}`;
  }
}