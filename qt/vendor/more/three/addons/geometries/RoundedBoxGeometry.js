import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["geometries/RoundedBoxGeometry"];
export const RoundedBoxGeometry = lib.RoundedBoxGeometry;
