import strings from "./strings.json";
export type Language = "de" | "en";
export const translate = (language: Language, key: string) =>
  (strings as Record<string, string[]>)[key]?.[language === "de" ? 0 : 1] ??
  key.replaceAll("_", " ");
export class HttpError extends Error {
  constructor(public status: number) {
    super(String(status));
  }
}
export async function api(
  path: string,
  method = "GET",
  body?: unknown,
  signal?: AbortSignal,
) {
  const reply = await fetch("/api/v2/" + path, {
    method,
    signal,
    headers: body === undefined ? {} : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  if (!reply.ok) throw new HttpError(reply.status);
  const text = await reply.text();
  if (!text) return null;
  return reply.headers.get("Content-Type")?.includes("json")
    ? JSON.parse(text)
    : text;
}
export const cap = (name: string) => "robot/capabilities/" + name;
export type Zone = {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  kind?: string;
};
export type Layer = {
  type: string;
  compressedPixels: number[];
  metaData: { segmentId?: string; name?: string; active?: boolean };
};
export type Entity = {
  type: string;
  points: number[];
  metaData: Record<string, any>;
};
export type RobotMap = {
  pixelSize: number;
  size: { x: number; y: number };
  layers: Layer[];
  entities: Entity[];
};
export type Attribute = {
  error?: { message: string; vendorErrorCode: string };
  __class: string;
  value?: string;
  level?: number;
  metaData: Record<string, any>;
};
export const points = ({ x1, y1, x2, y2 }: Zone) => ({
  pA: { x: x1, y: y1 },
  pB: { x: x2, y: y1 },
  pC: { x: x2, y: y2 },
  pD: { x: x1, y: y2 },
});
