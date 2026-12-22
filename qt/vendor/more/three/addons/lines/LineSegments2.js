import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["lines/LineSegments2"];
export const LineSegments2 = lib.LineSegments2;
