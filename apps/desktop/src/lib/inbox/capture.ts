import type { InboxCapture } from "../../bindings/InboxCapture";

const URL_RE = /^(?:https?:\/\/|www\.)\S+$/i;

/** A single URL is a link, anything else is text. Empty input captures nothing. */
export function classifyCapture(input: string): InboxCapture | null {
  const text = input.trim();
  if (!text) return null;
  if (URL_RE.test(text)) return { type: "link", url: /^www\./i.test(text) ? `https://${text}` : text, title: null };
  return { type: "text", text };
}

export const captureLabel = (c: InboxCapture | null): string => (c ? (c.type === "link" ? "Link" : c.type === "text" ? "Text" : "Files") : "");
