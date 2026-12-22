import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["geometries/DecalGeometry"];
export const DecalGeometry = lib.DecalGeometry;
export const DecalVertex = lib.DecalVertex;
