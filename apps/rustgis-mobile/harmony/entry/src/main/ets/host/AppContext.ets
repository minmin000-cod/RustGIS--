import { common } from '@kit.AbilityKit';

// Set by RustGisAbility in onCreate; read by the pickers, location, window and memory helpers.
export class AppContext {
  static context: common.UIAbilityContext | undefined = undefined;
  static filesDir: string = '';
  static cacheDir: string = '';
}