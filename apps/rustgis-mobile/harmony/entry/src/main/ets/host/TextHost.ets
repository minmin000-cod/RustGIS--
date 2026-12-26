import { emit, escapeField } from './Events';

export interface TextEntry {
  id: string;
  value: string;
  label: string;
  kind: string;
  done: string;
}

// The shell asks for typed text (rename, attribute value, search box, ...) and draws nothing
// itself under HarmonyOS yet; this intermediate layer is where that text is entered until the
// window is painted. Index.ets binds to the two AppStorage keys below.
export const TEXT_ENTRY_KEY: string = 'rustgis.text.entry';
export const TEXT_VALUE_KEY: string = 'rustgis.text.value';

export class TextHost {
  static currentId: string = '';

  static open(arg: string): string {
    let entry: TextEntry;
    try {
      entry = JSON.parse(arg) as TextEntry;
    } catch (e) {
      return 'err\ttext request wasn\'t understood';
    }
    // "One opened while another is open replaces it, which closes first."
    if (TextHost.currentId.length > 0 && TextHost.currentId !== entry.id) {
      emit(`text-closed\t${TextHost.currentId}`);
    }
    TextHost.currentId = entry.id;
    AppStorage.setOrCreate(TEXT_VALUE_KEY, entry.value);
    AppStorage.setOrCreate(TEXT_ENTRY_KEY, arg);
    return 'ok';
  }

  static typed(id: string, value: string): void {
    if (TextHost.currentId !== id) {
      return;
    }
    emit(`text\t${id}\t${escapeField(value)}`);
  }

  static close(): void {
    const id = TextHost.currentId;
    if (id.length === 0) {
      return;
    }
    TextHost.currentId = '';
    AppStorage.setOrCreate(TEXT_ENTRY_KEY, '');
    AppStorage.setOrCreate(TEXT_VALUE_KEY, '');
    emit(`text-closed\t${id}`);
  }
}