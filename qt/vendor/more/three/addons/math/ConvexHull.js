import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["math/ConvexHull"];
export const ConvexHull = lib.ConvexHull;
export const Face = lib.Face;
export const HalfEdge = lib.HalfEdge;
export const VertexNode = lib.VertexNode;
export const VertexList = lib.VertexList;
