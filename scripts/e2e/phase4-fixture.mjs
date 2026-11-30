import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [root] = process.argv.slice(2);
if (!root) throw new Error("Workspace path required");
for (const dir of [".researchos", "notes", "library/pdf", "sota"])
  mkdirSync(join(root, dir), { recursive: true });
writeFileSync(
  join(root, ".researchos/workspace.toml"),
  'version = 1\nname = "Literature fixture"\nkind = "research"\n',
);
writeFileSync(
  join(root, "notes/reader-report.md"),
  "# Literature report\n\n![[sota:benchmarks]]\n\nRead [@atlas2024] and compare the results.\n",
);

const body = (message) => "BT /F1 20 Tf 50 640 Td (" + message + ") Tj ET";
const stream = (message) =>
  "<< /Length " +
  body(message).length +
  " >>\nstream\n" +
  body(message) +
  "\nendstream";
const contents = [
  "<< /Type /Catalog /Pages 2 0 R >>",
  "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 600 700] /Resources << /Font << /F1 5 0 R >> >> >>",
  "<< /Type /Page /Parent 2 0 R /Contents 6 0 R >>",
  "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>",
  "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
  stream("Atlas introduction and methodology"),
  stream("Quasiparticle spectroscopy on the second page"),
  "<< /Title (Atlas of Methods) >>",
];
const offsets = [];
let pdf = "%PDF-1.4\n";
for (const [i, object] of contents.entries()) {
  offsets.push(Buffer.byteLength(pdf));
  pdf += i + 1 + " 0 obj\n" + object + "\nendobj\n";
}
const xref = Buffer.byteLength(pdf);
pdf += "xref\n0 " + (contents.length + 1) + "\n0000000000 65535 f \n";
for (const offset of offsets)
  pdf += String(offset).padStart(10, "0") + " 00000 n \n";
pdf +=
  "trailer\n<< /Root 1 0 R /Info 8 0 R /Size " +
  (contents.length + 1) +
  " >>\nstartxref\n" +
  xref +
  "\n%%EOF\n";
writeFileSync(join(root, "library/pdf/atlas2024.pdf"), pdf);

const keys = [
  "atlas2024",
  "metrics2024",
  ...Array.from({ length: 1_200 }, (_, i) => "trial-" + (i + 1)),
];
writeFileSync(
  join(root, "library/refs.bib"),
  keys
    .map((key) => {
      if (key === "atlas2024")
        return "@article{atlas2024, title={Atlas of Methods}, author={Lovelace, Ada}, year={2024}, file={pdf/atlas2024.pdf}}";
      if (key === "metrics2024")
        return "@article{metrics2024, title={Metrics and Measures}, author={Hopper, Grace}, year={2024}}";
      return "@misc{" + key + ", title={Benchmark " + key + "}, year={2024}}";
    })
    .join("\n"),
);
const matrix = {
  name: "Library benchmarks",
  description: "Throughput measured under identical conditions.",
  columns: [
    {
      key: "speed",
      label: "Speed & throughput",
      type: "metric",
      unit: "items/s",
      higherIsBetter: true,
    },
  ],
  rows: keys.map((paper, i) => ({
    paper,
    cells: { speed: { type: "number", value: i + 5 } },
  })),
};
writeFileSync(
  join(root, "sota/benchmarks.json"),
  JSON.stringify(matrix, null, 2),
);
