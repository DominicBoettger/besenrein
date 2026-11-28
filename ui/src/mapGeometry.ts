import type { Layer } from "./api";

type Span = [number, number];
type Edge = [number, number, number, number];
// Trace exposed boundaries of compressed horizontal pixel runs, including interior cutouts.
// This retains room outlines without allocating a full-resolution bitmap.
export function perimeter(runs: Layer["compressedPixels"]): Edge[] {
  const rows = new Map<number, Span[]>();
  for (let i = 0; i + 2 < runs.length; i += 3) {
    const [x, y, length] = [runs[i], runs[i + 1], runs[i + 2]];
    if (length <= 0) continue;
    const row = rows.get(y) ?? [];
    row.push([x, x + length]);
    rows.set(y, row);
  }
  for (const row of rows.values()) {
    row.sort((a, b) => a[0] - b[0]);
    let size = 0;
    for (const span of row) {
      if (size && row[size - 1][1] >= span[0])
        row[size - 1][1] = Math.max(row[size - 1][1], span[1]);
      else row[size++] = span;
    }
    row.length = size;
  }
  const edges: Edge[] = [];
  function exposed(row: Span[], neighbor: Span[], y: number) {
    let j = 0;
    for (const [start, end] of row) {
      let x = start;
      while (j < neighbor.length && neighbor[j][1] <= start) j++;
      for (let k = j; k < neighbor.length && neighbor[k][0] < end; k++) {
        if (neighbor[k][0] > x)
          edges.push([x, y, Math.min(end, neighbor[k][0]), y]);
        x = Math.max(x, neighbor[k][1]);
        if (x >= end) break;
      }
      if (x < end) edges.push([x, y, end, y]);
    }
  }
  for (const [y, row] of rows) {
    exposed(row, rows.get(y - 1) ?? [], y);
    exposed(row, rows.get(y + 1) ?? [], y + 1);
    for (const [x, end] of row)
      edges.push([x, y, x, y + 1], [end, y, end, y + 1]);
  }
  return edges;
}
