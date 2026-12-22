import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["math/MeshSurfaceSampler"];
export const MeshSurfaceSampler = lib.MeshSurfaceSampler;
