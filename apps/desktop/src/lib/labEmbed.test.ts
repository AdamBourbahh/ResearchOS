import { expect, it } from "vitest";
import { chartRequest } from "./labEmbed";
it("reads live chart targets", () => {
  expect(
    chartRequest("chart:a.csv,b.jsonl|metric=val_loss|smooth=0.8|band=std"),
  ).toMatchObject({
    runIds: ["a.csv", "b.jsonl"],
    metric: "val_loss",
    smooth: 0.8,
    band: "std",
  });
  expect(() => chartRequest("chart:a|smooth=NaN")).toThrow();
  expect(() => chartRequest("chart:")).toThrow();
});
