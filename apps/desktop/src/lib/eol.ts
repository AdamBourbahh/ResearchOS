export type Eol = "\n" | "\r\n";

/** The editor works on `\n`; files keep their own line endings (CRLF when it is the majority). */
export function detectEol(text: string): Eol {
  const crlf = (text.match(/\r\n/g) ?? []).length;
  const lf = (text.match(/\n/g) ?? []).length - crlf;
  return crlf > lf ? "\r\n" : "\n";
}
