import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';
import { BusinessError } from '@kit.BasicServicesKit';

interface SecretSaveArg {
  account: string;
  secret: string;
}

const SERVICE_UNAVAILABLE: number = 24000001;
const NOT_FOUND: number = 24000002;

function encode(text: string): Uint8Array {
  return new util.TextEncoder().encodeInto(text);
}

function decode(bytes: Uint8Array): string {
  return new util.TextDecoder().decodeToString(bytes);
}

function describe(e: Object): string {
  const error = e as BusinessError;
  if (error !== undefined && error !== null && error.message !== undefined && error.message.length > 0) {
    return error.message;
  }
  return JSON.stringify(e);
}

function errorCode(e: Object): number {
  const error = e as BusinessError;
  return error !== undefined && error !== null && error.code !== undefined ? error.code : -1;
}

// The account's saved sign-in secret, in HarmonyOS's Asset Store (the keystore-backed store that
// replaces Android's EncryptedFile/Keystore vault). The protocol is the one vaultanswer.rs reads:
// `ok\t<secret>`, `none`, `unavailable\t<why>`, `failed\terror\t<detail>`.
export class Secrets {
  static load(account: string): string {
    try {
      const query: asset.AssetMap = new Map();
      query.set(asset.Tag.ALIAS, encode(account));
      query.set(asset.Tag.RETURN_TYPE, asset.ReturnType.ALL);
      const found: Array<asset.AssetMap> = asset.querySync(query);
      if (found === undefined || found.length === 0) {
        return 'none';
      }
      const secret = found[0].get(asset.Tag.SECRET);
      if (secret === undefined || !(secret instanceof Uint8Array)) {
        return 'failed\terror\tThe saved sign-in has no secret in it.';
      }
      return `ok\t${decode(secret as Uint8Array)}`;
    } catch (e) {
      const code = errorCode(e as Object);
      if (code === NOT_FOUND) {
        return 'none';
      }
      if (code === SERVICE_UNAVAILABLE) {
        return 'unavailable\tThe system\'s secure store isn\'t available right now.';
      }
      return `failed\terror\t${describe(e as Object)}`;
    }
  }

  static save(arg: string): string {
    let request: SecretSaveArg;
    try {
      request = JSON.parse(arg) as SecretSaveArg;
    } catch (e) {
      return 'failed\terror\tThe secret request wasn\'t understood.';
    }
    try {
      const attrs: asset.AssetMap = new Map();
      attrs.set(asset.Tag.SECRET, encode(request.secret));
      attrs.set(asset.Tag.ALIAS, encode(request.account));
      attrs.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_FIRST_UNLOCKED);
      attrs.set(asset.Tag.CONFLICT_RESOLUTION, asset.ConflictResolution.OVERWRITE);
      asset.addSync(attrs);
      return 'ok';
    } catch (e) {
      const code = errorCode(e as Object);
      if (code === SERVICE_UNAVAILABLE) {
        return 'unavailable\tThe system\'s secure store isn\'t available right now.';
      }
      return `failed\terror\t${describe(e as Object)}`;
    }
  }

  static remove(account: string): string {
    try {
      const query: asset.AssetMap = new Map();
      query.set(asset.Tag.ALIAS, encode(account));
      asset.removeSync(query);
      return 'ok';
    } catch (e) {
      const code = errorCode(e as Object);
      if (code === NOT_FOUND) {
        return 'none';
      }
      if (code === SERVICE_UNAVAILABLE) {
        return 'unavailable\tThe system\'s secure store isn\'t available right now.';
      }
      return `failed\terror\t${describe(e as Object)}`;
    }
  }
}