export interface Series {
  id: string;
  x: Float32Array;
  y: Float32Array;
  lo?: Float32Array;
  hi?: Float32Array;
  nSource: number;
}

/** Strict ROS1 decoder. Every numeric array is a view into the original response. */
export function decodeSeries(buf: ArrayBuffer): Series[] {
  const dv = new DataView(buf);
  let offset = 16;
  const need = (bytes: number) => {
    if (bytes > buf.byteLength - offset)
      throw new Error("Truncated series response");
  };
  if (buf.byteLength < 16 || dv.getUint32(0, false) !== 0x524f5331)
    throw new Error("Bad series magic");
  if (dv.getUint16(4, true) !== 1)
    throw new Error("Unsupported series version");
  const kind = dv.getUint16(6, true),
    count = dv.getUint32(8, true),
    flags = dv.getUint32(12, true);
  if ((kind !== 1 && kind !== 2) || count > 64 || count === 0 || flags > 1)
    throw new Error("Invalid series header");
  const td = new TextDecoder("utf-8", { fatal: true });
  const out: Series[] = [];
  let sharedX: Float32Array | undefined;
  for (let i = 0; i < count; i++) {
    need(4);
    const idLen = dv.getUint32(offset, true);
    offset += 4;
    const padded = Math.ceil(idLen / 4) * 4;
    need(padded + 8);
    const id = td.decode(new Uint8Array(buf, offset, idLen));
    offset += padded;
    const n = dv.getUint32(offset, true),
      nSource = dv.getUint32(offset + 4, true);
    offset += 8;
    if (
      n > 8192 ||
      nSource < n ||
      (flags === 1 && sharedX && sharedX.length !== n)
    )
      throw new Error("Invalid series length");
    const take = () => {
      need(n * 4);
      const a = new Float32Array(buf, offset, n);
      offset += n * 4;
      return a;
    };
    const x = flags === 1 && sharedX ? sharedX : take();
    sharedX ??= x;
    const s: Series = { id, x, y: take(), nSource };
    if (kind === 2) {
      s.lo = take();
      s.hi = take();
    }
    out.push(s);
  }
  if (offset !== buf.byteLength) throw new Error("Trailing series bytes");
  return out;
}
