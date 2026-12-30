import React, { useLayoutEffect, useRef, useState } from "react";
import { perimeter } from "./mapGeometry";
import { RobotMap, Zone } from "./api";

type Props = {
  map: RobotMap | null;
  flat: boolean;
  stale: boolean;
  t: (s: string) => string;
  rooms: string[];
  zones: Zone[];
  mode: string;
  onRoom: (id: string) => void;
  onZone: (z: Zone) => void;
  onZonesChange?: (zones: Zone[]) => void;
  kind?: string;
};
const restrictionTypes = ["no_go_area", "no_mop_area", "virtual_wall"];
const corners = (z: Zone) =>
  z.kind === "wall"
    ? [
        [z.x1, z.y1],
        [z.x2, z.y2],
      ]
    : [
        [z.x1, z.y1],
        [z.x2, z.y1],
        [z.x1, z.y2],
        [z.x2, z.y2],
      ];
function wallDistance(z: Zone, x: number, y: number) {
  const dx = z.x2 - z.x1,
    dy = z.y2 - z.y1;
  const along = Math.max(
    0,
    Math.min(1, ((x - z.x1) * dx + (y - z.y1) * dy) / (dx * dx + dy * dy || 1)),
  );
  return Math.hypot(x - z.x1 - along * dx, y - z.y1 - along * dy);
}
export default function MapCanvas({
  map,
  flat,
  stale,
  t,
  rooms,
  zones,
  mode,
  onRoom,
  onZone,
  onZonesChange,
  kind,
}: Props) {
  const drawing = mode === "zones" || mode === "restrict";
  // Restrictions snap to whole map cells inside the outermost edge.
  const cell = mode === "restrict" ? map?.pixelSize || 1 : 0;
  const maxX = (map?.size.x || 0) - cell,
    maxY = (map?.size.y || 0) - cell;
  const ref = useRef<HTMLCanvasElement>(null),
    inverse = useRef(new DOMMatrix());
  const drag = useRef<{ x: number; y: number; cx: number; cy: number } | null>(
    null,
  );
  const [size, resize] = useState([400, 330]),
    [zoom, setZoom] = useState(1),
    [pan, setPan] = useState([0, 0]);
  const editing = useRef<{ index: number; corner: number } | null>(null);
  const origin = useRef([0, 0]);
  const [obstacle, inspect] = useState<number | null>(null);
  const obstacles = map?.entities.filter((e) => e.type === "obstacle") || [];
  const [preview, setPreview] = useState<Zone | null>(null);
  useLayoutEffect(() => {
    const node = ref.current!;
    const observer = new ResizeObserver(() =>
      resize([node.clientWidth, node.clientHeight]),
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    const canvas = ref.current!,
      g = canvas.getContext("2d")!;
    const [w, h] = size,
      dpr = window.devicePixelRatio || 1;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    if (!map || !map.size.x || !w || !h) return;
    const pixel = map.pixelSize,
      floors = map.layers.filter(
        (l) => l.type === "segment" || l.type === "floor",
      );
    let left = Infinity,
      top = Infinity,
      right = 0,
      bottom = 0;
    for (const layer of map.layers) {
      const a = layer.compressedPixels;
      for (let i = 0; i < a.length; i += 3) {
        left = Math.min(left, a[i] * pixel);
        top = Math.min(top, a[i + 1] * pixel);
        right = Math.max(right, (a[i] + a[i + 2]) * pixel);
        bottom = Math.max(bottom, (a[i + 1] + 1) * pixel);
      }
    }
    if (!Number.isFinite(left)) return;
    const angle = flat ? 0 : (-20 * Math.PI) / 180,
      squash = flat ? 1 : 0.66;
    const mw = right - left,
      mh = bottom - top;
    const scale =
      0.82 *
      zoom *
      Math.min(
        w / (mw * Math.abs(Math.cos(angle)) + mh * Math.abs(Math.sin(angle))),
        h /
          (squash *
            (mh * Math.abs(Math.cos(angle)) + mw * Math.abs(Math.sin(angle)))),
      );
    if (!Number.isFinite(scale) || scale <= 0) return;
    const matrix = new DOMMatrix()
      .translate(w / 2 + pan[0], h / 2 + pan[1])
      .scale(scale, scale * squash)
      .rotate(flat ? 0 : -20)
      .translate(-(left + right) / 2, -(top + bottom) / 2);
    inverse.current = matrix.inverse();
    const transform = (dy = 0) =>
      g.setTransform(
        matrix.a * dpr,
        matrix.b * dpr,
        matrix.c * dpr,
        matrix.d * dpr,
        matrix.e * dpr,
        (matrix.f + dy) * dpr,
      );
    transform();
    g.globalAlpha = stale ? 0.52 : 1;
    function layerPixels(layer: (typeof floors)[number], color: string) {
      g.fillStyle = color;
      const a = layer.compressedPixels;
      for (let i = 0; i < a.length; i += 3)
        g.fillRect(
          a[i] * pixel,
          a[i + 1] * pixel,
          pixel * a[i + 2] + 0.2,
          pixel + 0.2,
        );
    }
    const outlines = new Map<(typeof floors)[number], Path2D>();
    for (const l of floors) {
      layerPixels(
        l,
        rooms.includes(l.metaData.segmentId || "")
          ? "#4a3a24"
          : !mode && l.metaData.active
            ? "#4a3a24"
            : ["#263d39", "#243038", "#282e39"][
                Number(l.metaData.segmentId || 0) % 3
              ],
      );
      if (rooms.includes(l.metaData.segmentId || "") || l.metaData.active) {
        const outline = new Path2D();
        for (const [x, y, endX, endY] of perimeter(l.compressedPixels)) {
          outline.moveTo(pixel * x, pixel * y);
          outline.lineTo(pixel * endX, pixel * endY);
        }
        outlines.set(l, outline);
      }
    }
    const walls = map.layers.filter((l) => l.type === "wall");
    for (let i = 0; i <= (flat ? 0 : 11); i++) {
      transform(-i);
      const t = flat ? 1 : i / 11;
      const color =
        "rgb(" +
        [18 + 35 * t, 21 + 41 * t, 26 + 49 * t].map(Math.round).join(",") +
        ")";
      for (const l of walls) layerPixels(l, color);
    }
    transform();
    for (const outline of outlines.values()) {
      g.strokeStyle = "#f2a33a";
      g.lineWidth = 2 / scale;
      g.stroke(outline);
    }
    for (const e of map.entities) {
      if (mode && e.type.includes("path")) continue;
      if (mode === "restrict" && restrictionTypes.includes(e.type)) continue;
      const a = e.points;
      if (a.length < 2) continue;
      if (a.length === 2) {
        const robot = e.type === "robot_position",
          dock = e.type === "charger_location";
        const point = new DOMPoint(a[0], a[1]).matrixTransform(matrix);
        g.save();
        g.setTransform(dpr, 0, 0, dpr, 0, 0);
        g.translate(point.x, point.y);
        if (robot) {
          g.shadowColor = "#f2a33a";
          g.shadowBlur = 12;
          g.fillStyle = "#ffe2a6";
          g.beginPath();
          g.arc(0, 0, 7, 0, Math.PI * 2);
          g.fill();
          g.shadowBlur = 0;
          g.rotate(
            (((e.metaData.angle || 0) + (flat ? 0 : -20)) * Math.PI) / 180,
          );
          g.fillStyle = "#80501a";
          g.fillRect(-3, -6, 6, 3);
        } else if (dock) {
          g.fillStyle = "#4cc9a6";
          g.fillRect(-7, -4, 14, 8);
        } else {
          g.fillStyle = "#ff9a77";
          g.beginPath();
          g.moveTo(0, -8);
          g.lineTo(8, 6);
          g.lineTo(-8, 6);
          g.closePath();
          g.fill();
          g.fillStyle = "#211b1b";
          g.font = "bold 12px Inter,sans-serif";
          g.textAlign = "center";
          g.fillText("!", 0, 4);
        }
        g.restore();
        continue;
      }
      g.beginPath();
      g.moveTo(a[0], a[1]);
      for (let i = 2; i < a.length; i += 2) g.lineTo(a[i], a[i + 1]);
      if (e.type.includes("path")) {
        g.strokeStyle = "#f2a33a";
        g.lineWidth = 2 / scale;
        g.setLineDash(
          e.type === "predicted_path" ? [5 / scale, 4 / scale] : [],
        );
        g.stroke();
        g.setLineDash([]);
      } else {
        g.fillStyle = e.type.includes("carpet")
          ? "#8295a433"
          : e.type === "active_zone"
            ? "#f2a33a33"
            : "#ff7a6644";
        g.strokeStyle = e.type.includes("carpet") ? "#8295a4" : "#ff7a66";
        g.lineWidth = 1 / scale;
        g.fill();
        g.stroke();
      }
    }
    for (const z of [
      ...zones.filter((_, i) => i !== editing.current?.index),
      ...(preview ? [preview] : []),
    ]) {
      const color = !z.kind
        ? "#f2a33a"
        : z.kind === "mop"
          ? "#6db3ff"
          : "#ff7a66";
      g.strokeStyle = color;
      if (z.kind === "wall") {
        g.lineWidth = 4 / scale;
        g.beginPath();
        g.moveTo(z.x1, z.y1);
        g.lineTo(z.x2, z.y2);
        g.stroke();
      } else {
        g.fillStyle = color + "33";
        g.fillRect(z.x1, z.y1, z.x2 - z.x1, z.y2 - z.y1);
        g.lineWidth = 2 / scale;
        g.strokeRect(z.x1, z.y1, z.x2 - z.x1, z.y2 - z.y1);
      }
      g.fillStyle = z.kind ? "#edeff4" : "#ffd18c";
      for (const [x, y] of corners(z))
        g.fillRect(x - 3 / scale, y - 3 / scale, 6 / scale, 6 / scale);
    }
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.font = "500 12px Inter,sans-serif";
    g.textAlign = "center";
    g.lineWidth = 3;
    g.strokeStyle = "#11171d";
    g.fillStyle = "#edeff4";
    const labels: { x: number; y: number; w: number }[] = [];
    const sorted = [...floors].sort(
      (a, b) =>
        Number(rooms.includes(b.metaData.segmentId || "")) -
        Number(rooms.includes(a.metaData.segmentId || "")),
    );
    for (const layer of sorted) {
      if (!layer.metaData.segmentId) continue;
      const a = layer.compressedPixels;
      let x = 0,
        y = 0,
        n = 0;
      for (let i = 0; i < a.length; i += 3) {
        x += (a[i] + a[i + 2] / 2) * a[i + 2];
        y += (a[i + 1] + 0.5) * a[i + 2];
        n += a[i + 2];
      }
      if (!n) continue;
      const p = new DOMPoint((pixel * x) / n, (pixel * y) / n).matrixTransform(
        matrix,
      );
      const name =
        layer.metaData.name || t("room") + " " + layer.metaData.segmentId;
      const half = g.measureText(name).width / 2 + 2;
      const baseline = [p.y, p.y + 14, p.y - 14, p.y + 28].find((y) =>
        labels.every(
          (other) =>
            Math.abs(other.y - y) >= 13 ||
            Math.abs(other.x - p.x) >= other.w + half,
        ),
      );
      if (baseline === undefined) continue;
      p.y = baseline;
      labels.push({ x: p.x, y: p.y, w: half });
      g.strokeText(name, p.x, p.y);
      g.fillText(name, p.x, p.y);
      const index = rooms.indexOf(layer.metaData.segmentId);
      if (mode === "rooms" && index >= 0) {
        g.save();
        g.fillStyle = "#f2a33a";
        g.beginPath();
        g.arc(p.x, p.y - 21, 10, 0, 2 * Math.PI);
        g.fill();
        g.fillStyle = "#1a1204";
        g.textBaseline = "middle";
        g.fillText(String(index + 1), p.x, p.y - 21);
        g.restore();
      }
    }
    if (drawing) {
      zones.forEach((z, i) => {
        const p = new DOMPoint(
          (z.x1 + z.x2) / 2,
          (z.y1 + z.y2) / 2,
        ).matrixTransform(matrix);
        g.fillStyle = "#f2a33a";
        g.beginPath();
        g.arc(p.x, p.y, 10, 0, 2 * Math.PI);
        g.fill();
        g.fillStyle = "#1a1204";
        g.textBaseline = "middle";
        g.fillText(String(i + 1), p.x, p.y);
      });
    }
  }, [map, flat, size, zoom, pan, stale, rooms, zones, preview, mode, t]);
  function at(e: React.PointerEvent) {
    const box = e.currentTarget.getBoundingClientRect();
    const p = new DOMPoint(
      e.clientX - box.left,
      e.clientY - box.top,
    ).matrixTransform(inverse.current);
    const step = cell || 1;
    return {
      x: Math.max(0, Math.min(maxX, Math.round(p.x / step) * step)),
      y: Math.max(0, Math.min(maxY, Math.round(p.y / step) * step)),
    };
  }
  function rectangle(x: number, y: number): Zone {
    const a = drag.current!;
    const edit = editing.current;
    if (edit) {
      const z = zones[edit.index];
      if (edit.corner === -1) {
        const dx = Math.max(
          -Math.min(z.x1, z.x2),
          Math.min(x - a.x, maxX - Math.max(z.x1, z.x2)),
        );
        const dy = Math.max(
          -Math.min(z.y1, z.y2),
          Math.min(y - a.y, maxY - Math.max(z.y1, z.y2)),
        );
        return {
          ...z,
          x1: z.x1 + dx,
          x2: z.x2 + dx,
          y1: z.y1 + dy,
          y2: z.y2 + dy,
        };
      }
      if (z.kind === "wall")
        return edit.corner === 0
          ? { ...z, x1: x, y1: y }
          : { ...z, x2: x, y2: y };
      const fixedX = edit.corner % 2 === 0 ? z.x2 : z.x1,
        fixedY = edit.corner < 2 ? z.y2 : z.y1;
      return {
        ...z,
        x1: Math.min(x, fixedX),
        x2: Math.max(x, fixedX),
        y1: Math.min(y, fixedY),
        y2: Math.max(y, fixedY),
      };
    }
    if (kind === "wall") return { kind, x1: a.x, y1: a.y, x2: x, y2: y };
    return {
      ...(kind ? { kind } : {}),
      x1: Math.min(a.x, x),
      x2: Math.max(a.x, x),
      y1: Math.min(a.y, y),
      y2: Math.max(a.y, y),
    };
  }
  const robot = map?.entities.find(
    (entity) => entity.type === "robot_position",
  );
  const pathPoints = map?.entities
    .filter((entity) => entity.type === "path")
    .reduce((count, entity) => count + Math.floor(entity.points.length / 2), 0);
  const description = robot
    ? t("robotCoords") +
      " " +
      robot.points.join(", ") +
      " cm. " +
      t("pathPoints") +
      " " +
      pathPoints
    : t("loading");
  return (
    <div className="mapScene">
      <canvas
        aria-label={t("map")}
        role="img"
        tabIndex={0}
        aria-keyshortcuts="ArrowUp ArrowDown ArrowLeft ArrowRight + - Home"
        onKeyDown={(e) => {
          const deltas: Record<string, number[]> = {
            ArrowLeft: [20, 0],
            ArrowRight: [-20, 0],
            ArrowUp: [0, 20],
            ArrowDown: [0, -20],
          };
          if (deltas[e.key]) {
            const [dx, dy] = deltas[e.key];
            setPan(([x, y]) => [x + dx, y + dy]);
          } else if (e.key === "+" || e.key === "=")
            setZoom((z) => Math.min(5, z * 1.3));
          else if (e.key === "-") setZoom((z) => Math.max(0.5, z / 1.3));
          else if (e.key === "Home") {
            setZoom(1);
            setPan([0, 0]);
          } else return;
          e.preventDefault();
        }}
        aria-description={description}
        ref={ref}
        onPointerDown={(e) => {
          const p = at(e);
          drag.current = { ...p, cx: e.clientX, cy: e.clientY };
          origin.current = [e.clientX, e.clientY];
          editing.current = null;
          if (drawing && onZonesChange) {
            const m = inverse.current.inverse();
            for (let i = zones.length - 1; i >= 0; i--) {
              const z = zones[i];
              const corner = corners(z).findIndex(
                ([x, y]) => Math.hypot((x - p.x) * m.a, (y - p.y) * m.d) <= 12,
              );
              if (
                corner >= 0 ||
                (z.kind === "wall"
                  ? wallDistance(z, p.x, p.y) * m.a <= 12
                  : p.x >= z.x1 && p.x <= z.x2 && p.y >= z.y1 && p.y <= z.y2)
              ) {
                editing.current = { index: i, corner };
                break;
              }
            }
          }
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          const a = drag.current;
          if (!a) return;
          if (drawing) {
            const p = at(e);
            setPreview(rectangle(p.x, p.y));
          } else if (!mode) {
            const dx = e.clientX - a.cx,
              dy = e.clientY - a.cy;
            setPan(([x, y]) => [x + dx, y + dy]);
            a.cx = e.clientX;
            a.cy = e.clientY;
          }
        }}
        onPointerCancel={() => {
          editing.current = null;
          drag.current = null;
          setPreview(null);
        }}
        onPointerUp={(e) => {
          if (!drag.current || !map) return;
          const p = at(e);
          if (drawing) {
            const z = rectangle(p.x, p.y);
            if (
              z.kind === "wall"
                ? z.x1 !== z.x2 || z.y1 !== z.y2
                : z.x1 < z.x2 && z.y1 < z.y2
            ) {
              if (editing.current)
                onZonesChange?.(
                  zones.map((old, i) =>
                    i === editing.current?.index ? z : old,
                  ),
                );
              else onZone(z);
            }
          }
          if (mode === "rooms") {
            const x = Math.floor(p.x / map.pixelSize),
              y = Math.floor(p.y / map.pixelSize);
            for (const l of map.layers) {
              const a = l.compressedPixels;
              if (
                l.metaData.segmentId &&
                a.some(
                  (v, i) =>
                    i % 3 === 0 && y === a[i + 1] && x >= v && x < v + a[i + 2],
                )
              )
                onRoom(l.metaData.segmentId);
            }
          }
          if (
            !mode &&
            Math.hypot(
              e.clientX - origin.current[0],
              e.clientY - origin.current[1],
            ) < 5
          ) {
            const m = inverse.current.inverse();
            const i = obstacles.findIndex((o) => {
              const point = new DOMPoint(
                o.points[0] - p.x,
                o.points[1] - p.y,
                0,
                0,
              ).matrixTransform(m);
              return Math.hypot(point.x, point.y) <= 22;
            });
            inspect(i < 0 ? null : i);
          }
          editing.current = null;
          drag.current = null;
          setPreview(null);
        }}
      />
      {!mode && obstacles.length > 0 && (
        <details
          className="obstacleMenu"
          open={obstacle !== null}
          onToggle={(e) => {
            if (!e.currentTarget.open) inspect(null);
          }}
        >
          <summary>
            {t("obstacles")} ({obstacles.length})
          </summary>
          <div>
            {obstacles.map((o, i) => (
              <button key={o.metaData.id || i} onClick={() => inspect(i)}>
                {o.metaData.label || t("obstacle")}
              </button>
            ))}
          </div>
          {obstacle !== null &&
            obstacles[obstacle]?.metaData.image &&
            !stale && (
              <img
                alt={obstacles[obstacle].metaData.label}
                src={
                  "/api/v2/robot/capabilities/ObstacleImagesCapability/img/" +
                  encodeURIComponent(obstacles[obstacle].metaData.id)
                }
              />
            )}
        </details>
      )}
      <div className="zoom">
        <button
          aria-label={t("zoomIn")}
          onClick={() => setZoom((z) => Math.min(5, z * 1.3))}
        >
          +
        </button>
        <button
          aria-label={t("zoomOut")}
          onClick={() => setZoom((z) => Math.max(0.5, z / 1.3))}
        >
          −
        </button>
        <button
          aria-label={t("reset")}
          onClick={() => {
            setZoom(1);
            setPan([0, 0]);
          }}
        >
          ⌖
        </button>
      </div>
    </div>
  );
}
