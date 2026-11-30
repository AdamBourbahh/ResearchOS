import { describe, expect, it } from "vitest";
import { decodeSeries } from "./binary";
function fixture(kind = 1, shared = false): ArrayBuffer {
  const bytes: number[] = [];
  const add = (v: number, width = 4) => {
    for (let i = 0; i < width; i++) bytes.push((v >>> (i * 8)) & 255);
  };
  bytes.push(82, 79, 83, 49);
  add(1, 2);
  add(kind, 2);
  add(2);
  add(shared ? 1 : 0);
  const floats = (values: number[]) => {
    for (const v of values) {
      const a = new DataView(new ArrayBuffer(4));
      a.setFloat32(0, v, true);
      bytes.push(...new Uint8Array(a.buffer));
    }
  };
  for (let i = 0; i < 2; i++) {
    add(1);
    bytes.push(97 + i, 0, 0, 0);
    add(2);
    add(100);
    if (!shared || i === 0) floats([0, 1]);
    floats([1, NaN]);
    if (kind === 2) {
      floats([0, 0]);
      floats([2, 2]);
    }
  }
  return new Uint8Array(bytes).buffer;
}
describe("ROS1", () => {
  it("views the original buffer, shares x and retains gaps/bands", () => {
    const buf = fixture(2, true);
    const s = decodeSeries(buf);
    expect(s[0]!.y.buffer).toBe(buf);
    expect(s[0]!.x).toBe(s[1]!.x);
    expect(s[0]!.hi?.[0]).toBe(2);
    expect(s[0]!.y[1]).toBeNaN();
    expect(s[0]!.nSource).toBe(100);
  });
  it("rejects malformed and truncated payloads", () => {
    const b = fixture();
    for (let i = 0; i < b.byteLength; i++)
      expect(() => decodeSeries(b.slice(0, i))).toThrow();
    for (const [offset, value] of [
      [0, 0],
      [4, 2],
      [6, 3],
      [8, 65],
      [12, 2],
      [16, 0xffffffff],
      [24, 8193],
    ]) {
      const bad = b.slice(0);
      new DataView(bad).setUint32(offset!, value!, true);
      expect(() => decodeSeries(bad)).toThrow();
    }
    expect(() =>
      decodeSeries(new Uint8Array([...new Uint8Array(b), 0]).buffer),
    ).toThrow();
  });
});
