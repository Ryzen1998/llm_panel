// @react-three/drei: the parts used most. Left out: what fetches from a CDN (HDR presets, matcaps, the default
// font's files), video, faces and splats, and three-mesh-bvh (0.7.8 is marked as not matching three 0.159).
import * as React from "react";
import * as THREE from "three";
import { Environment, Lightformer, useEnvironment } from "./environment.jsx";
const parts = [
  require("@react-three/drei/core/OrbitControls"), require("@react-three/drei/core/MapControls"), require("@react-three/drei/core/FlyControls"),
  require("@react-three/drei/core/FirstPersonControls"), require("@react-three/drei/core/PointerLockControls"),
  require("@react-three/drei/core/TransformControls"), require("@react-three/drei/core/TrackballControls"), require("@react-three/drei/core/ArcballControls"),
  require("@react-three/drei/web/PresentationControls"), require("@react-three/drei/web/KeyboardControls"), require("@react-three/drei/web/ScrollControls"),
  require("@react-three/drei/core/PerspectiveCamera"), require("@react-three/drei/core/OrthographicCamera"), require("@react-three/drei/core/CameraShake"),
  require("@react-three/drei/core/shapes"), require("@react-three/drei/core/RoundedBox"), require("@react-three/drei/core/Text3D"),
  require("@react-three/drei/core/Line"), require("@react-three/drei/core/QuadraticBezierLine"), require("@react-three/drei/core/CubicBezierLine"),
  require("@react-three/drei/core/CatmullRomLine"), require("@react-three/drei/core/Edges"), require("@react-three/drei/core/Outlines"),
  require("@react-three/drei/core/Trail"), require("@react-three/drei/core/Instances"), require("@react-three/drei/core/Points"),
  require("@react-three/drei/core/PointMaterial"), require("@react-three/drei/core/Segments"), require("@react-three/drei/core/Clone"),
  require("@react-three/drei/core/Float"), require("@react-three/drei/core/Billboard"), require("@react-three/drei/core/Center"),
  require("@react-three/drei/core/Bounds"), require("@react-three/drei/core/Stage"), require("@react-three/drei/core/Backdrop"),
  require("@react-three/drei/core/Shadow"), require("@react-three/drei/core/ContactShadows"), require("@react-three/drei/core/AccumulativeShadows"),
  require("@react-three/drei/core/BakeShadows"), require("@react-three/drei/core/softShadows"), require("@react-three/drei/core/SpotLight"),
  require("@react-three/drei/core/Sky"), require("@react-three/drei/core/Stars"), require("@react-three/drei/core/Sparkles"), require("@react-three/drei/core/Grid"),
  require("@react-three/drei/core/GradientTexture"), require("@react-three/drei/core/MeshDistortMaterial"), require("@react-three/drei/core/MeshWobbleMaterial"),
  require("@react-three/drei/core/MeshReflectorMaterial"), require("@react-three/drei/core/MeshTransmissionMaterial"), require("@react-three/drei/core/shaderMaterial"),
  require("@react-three/drei/core/GizmoHelper"), require("@react-three/drei/core/GizmoViewport"), require("@react-three/drei/core/GizmoViewcube"),
  require("@react-three/drei/core/Helper"), require("@react-three/drei/core/Stats"), require("@react-three/drei/core/Fbo"), require("@react-three/drei/core/Hud"),
  require("@react-three/drei/core/RenderTexture"), require("@react-three/drei/core/Texture"), require("@react-three/drei/core/Gltf"),
  require("@react-three/drei/core/useAnimations"), require("@react-three/drei/core/Progress"), require("@react-three/drei/core/Preload"),
  require("@react-three/drei/core/AdaptiveDpr"), require("@react-three/drei/core/AdaptiveEvents"), require("@react-three/drei/core/PerformanceMonitor"),
  require("@react-three/drei/core/MarchingCubes"), require("@react-three/drei/core/useAspect"), require("@react-three/drei/core/Detailed"),
  require("@react-three/drei/web/Html"), require("@react-three/drei/web/Loader"), require("@react-three/drei/web/useCursor"), require("@react-three/drei/web/Select"),
];

// Text drawn on a canvas: drei's own fetches its font from a CDN
export const Text = React.forwardRef(function Text(p, ref) {
  const { children, color = "white", fontSize = 0.1, maxWidth = Infinity, anchorX = "center", anchorY = "middle", textAlign = "left", lineHeight = 1.2,
    outlineWidth = 0, outlineColor = "black", fontWeight = "normal", fontStyle = "normal", font, letterSpacing, material, fillOpacity = 1, characters, onSync, ...rest } = p;
  const words = React.Children.toArray(children).filter(c => typeof c === "string" || typeof c === "number").join("");
  const others = React.Children.toArray(children).filter(c => React.isValidElement(c));
  const made = React.useMemo(() => {
    const px = 96, canvas = document.createElement("canvas"), g = canvas.getContext("2d");
    const face = `${fontStyle} ${fontWeight} ${px}px Inter, system-ui, sans-serif`;
    g.font = face;
    const lines = [], wide = maxWidth / fontSize * px;
    for (const para of words.split("\n")) {
      let line = "";
      for (const w of para.split(" ")) {
        const next = line ? line + " " + w : w;
        if (line && g.measureText(next).width > wide) { lines.push(line); line = w; } else line = next;
      }
      lines.push(line);
    }
    const edge = (typeof outlineWidth === "string" ? parseFloat(outlineWidth) / 100 : outlineWidth / fontSize) * px, pad = 8 + edge;
    const width = Math.max(1, ...lines.map(l => g.measureText(l).width)), step = lineHeight * px;
    canvas.width = Math.ceil(width + 2 * pad); canvas.height = Math.ceil(step * lines.length + 2 * pad);
    g.font = face; g.textBaseline = "middle"; g.textAlign = textAlign === "justify" ? "left" : textAlign; g.lineJoin = "round";
    const x = textAlign === "center" ? canvas.width / 2 : textAlign === "right" ? canvas.width - pad : pad;
    lines.forEach((l, i) => {
      const y = pad + step * (i + 0.5);
      if (edge) { g.strokeStyle = new THREE.Color(outlineColor).getStyle(); g.lineWidth = 2 * edge; g.strokeText(l, x, y); }
      g.fillStyle = "#" + new THREE.Color(color).getHexString(); g.fillText(l, x, y);
    });
    const map = new THREE.CanvasTexture(canvas);
    map.colorSpace = THREE.SRGBColorSpace; map.anisotropy = 8;
    return { map, w: canvas.width / px * fontSize, h: canvas.height / px * fontSize, pad: pad / px * fontSize };
  }, [words, color, fontSize, maxWidth, textAlign, lineHeight, outlineWidth, outlineColor, fontWeight, fontStyle]);
  React.useEffect(() => () => made.map.dispose(), [made]);
  const at = (a, size, names) => a === names[0] ? size / 2 - made.pad : a === names[1] ? -size / 2 + made.pad : typeof a === "number" ? size / 2 - made.pad - a : 0;
  const geometry = React.useMemo(() => {
    const g = new THREE.PlaneGeometry(made.w, made.h);
    g.translate(at(anchorX, made.w, ["left", "right"]), -at(anchorY, made.h, ["top", "bottom"]), 0);
    return g;
  }, [made, anchorX, anchorY]);
  return <mesh ref={ref} geometry={geometry} {...rest}>
    <meshBasicMaterial map={made.map} transparent opacity={fillOpacity} side={THREE.DoubleSide} toneMapped={false} depthWrite={false} />
    {others.filter(c => typeof c.type !== "string" || !/Material$/.test(c.type))}
  </mesh>;
});
module.exports = Object.assign({}, ...parts, { Text, Environment, Lightformer, useEnvironment });
