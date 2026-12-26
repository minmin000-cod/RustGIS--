import { NativeBridge } from './Bridge';

// Events travel to Rust as tab-separated protocol lines; see crates/engine/src/platform.rs for
// Event::parse. Rust splits on tabs and unescapes only the `text` payload, so free text goes
// through escapeField, and one-field values (names) lose their tabs and line breaks.
export function escapeField(text: string): string {
  return text
    .replaceAll('\\', '\\\\')
    .replaceAll('\t', '\\t')
    .replaceAll('\n', '\\n')
    .replaceAll('\r', '\\r');
}

export function cleanName(name: string): string {
  const cleaned = name.replace(/[\t\r\n]/g, ' ').trim();
  return cleaned.length > 0 ? cleaned : 'file';
}

export function cleanLine(text: string): string {
  return text.replace(/[\t\r\n]+/g, ' ').trim();
}

export function emit(line: string): void {
  NativeBridge.pushEvent(cleanLine(line));
}