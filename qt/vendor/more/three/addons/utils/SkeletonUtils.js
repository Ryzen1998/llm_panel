import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["utils/SkeletonUtils"];
export const retarget = lib.retarget;
export const retargetClip = lib.retargetClip;
export const clone = lib.clone;
