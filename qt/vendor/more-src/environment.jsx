// drei's <Environment>: its presets are photographs on a CDN, so every one is three's own lit room here.
import * as React from "react";
import * as THREE from "three";
import { createPortal, useThree } from "@react-three/fiber";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
const TINT = { sunset: "#ffb27a", dawn: "#ffd2b0", night: "#26304f", forest: "#cfe3c0", warehouse: "#fff4e0", city: "#eef3ff", studio: "#ffffff" };
export function useEnvironment({ preset } = {}) {
  const gl = useThree(s => s.gl);
  const made = React.useMemo(() => {
    const pmrem = new THREE.PMREMGenerator(gl), room = new RoomEnvironment(gl);
    if (TINT[preset]) room.traverse(o => { if (o.isMesh && o.material && o.material.color && !o.material.isMeshBasicMaterial) o.material.color.multiply(new THREE.Color(TINT[preset])); });
    const target = pmrem.fromScene(room, 0.04);
    pmrem.dispose();
    return target;
  }, [gl, preset]);
  React.useEffect(() => () => made.dispose(), [made]);
  return made.texture;
}
function Room({ preset, background, blur, backgroundBlurriness = blur || 0, scene }) {
  const own = useThree(s => s.scene), texture = useEnvironment({ preset });
  React.useLayoutEffect(() => {
    const to = scene ? scene.current || scene : own, was = [to.background, to.environment, to.backgroundBlurriness];
    if (background !== "only") to.environment = texture;
    if (background) { to.background = texture; to.backgroundBlurriness = backgroundBlurriness; }
    return () => { [to.background, to.environment, to.backgroundBlurriness] = was; };
  }, [texture, background, scene, own]);
  return null;
}
function Lit({ children, resolution = 256, background }) {
  const gl = useThree(s => s.gl), own = useThree(s => s.scene);
  const [room] = React.useState(() => new THREE.Scene());
  React.useLayoutEffect(() => {
    const pmrem = new THREE.PMREMGenerator(gl), target = pmrem.fromScene(room), was = [own.background, own.environment];
    own.environment = target.texture;
    if (background) own.background = target.texture;
    return () => { [own.background, own.environment] = was; target.dispose(); pmrem.dispose(); };
  }, [gl, own, room, background]);
  return createPortal(children, room);
}
export function Environment(p) { return p.children ? <Lit {...p} /> : <Room {...p} />; }
export const Lightformer = React.forwardRef(function Lightformer({ args, map, toneMapped = false, color = "white", form = "rect", intensity = 1, scale = 1, target, children, ...rest }, ref) {
  const mine = React.useRef();
  React.useImperativeHandle(ref, () => mine.current);
  React.useLayoutEffect(() => { if (target) mine.current.lookAt(Array.isArray(target) ? new THREE.Vector3(...target) : new THREE.Vector3(0, 0, 0)); }, [target]);
  const s = Array.isArray(scale) && scale.length === 2 ? [...scale, 1] : scale;
  const c = new THREE.Color(color).multiplyScalar(intensity);
  return <mesh ref={mine} scale={s} {...rest}>
    {form === "circle" ? <ringGeometry args={args || [0, 0.5, 64]} /> : form === "ring" ? <ringGeometry args={args || [0.25, 0.5, 64]} /> : <planeGeometry args={args} />}
    {children || <meshBasicMaterial toneMapped={toneMapped} map={map} side={THREE.DoubleSide} color={c} />}
  </mesh>;
});
export const EnvironmentMap = Environment, EnvironmentCube = Environment, EnvironmentPortal = Environment;
