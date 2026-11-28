import React from "react";
const paths: Record<string, string> = {
  home: "M3 11l9-8 9 8 M5 10v10h14V10",
  map: "M9 4L3 6v14l6-2 6 2 6-2V4l-6 2z M9 4v14 M15 6v14",
  schedule: "M12 8v5l3 2 M21 12a9 9 0 11-18 0 9 9 0 0118 0",
  settings: "M4 6h10m4 0h2M4 12h3m4 0h9M4 18h8m4 0h4 M14 4v4m-7 2v4m5 2v4",
  job: "M12 3l2.5 6.5L21 12l-6.5 2.5L12 21l-2.5-6.5L3 12l6.5-2.5z",
  sensors: "M12 2v4m0 12v4M2 12h4m12 0h4 M17 12a5 5 0 11-10 0 5 5 0 0110 0",
  general: "M5 4h14v16H5z M9 8h6 M9 12h6 M9 16h4",
  station: "M4 11l8-7 8 7v9H4z",
  system: "M3 4h18v12H3z M8 20h8m-4-4v4",
  favorites: "M12 3l3 6 6 .8-4.5 4.5 1 6L12 17l-5.5 3.3 1-6L3 9.8 6-.8z",
};
export default function Icon({ name }: { name: string }) {
  return (
    <svg
      width="20"
      height="20"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.6"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={paths[name] || paths.settings} />
    </svg>
  );
}
