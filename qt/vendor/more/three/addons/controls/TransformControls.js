import "/lib/esm/three.js";
if (!globalThis.lpThreeAddons) await __lpScript("/lib/three-addons.js");
const lib = globalThis.lpThreeAddons["controls/TransformControls"];
export const TransformControls = lib.TransformControls;
export const TransformControlsGizmo = lib.TransformControlsGizmo;
export const TransformControlsPlane = lib.TransformControlsPlane;
