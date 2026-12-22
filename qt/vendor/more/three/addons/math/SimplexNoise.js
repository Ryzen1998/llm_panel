import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["math/SimplexNoise"];
export const SimplexNoise = lib.SimplexNoise;
