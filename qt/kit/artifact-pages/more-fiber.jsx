import React, { useRef } from 'react';
import { Canvas, useFrame } from '@react-three/fiber';
import { OrbitControls, Text, Environment, Float, Stars, Html, ContactShadows, MeshDistortMaterial, RoundedBox, Sphere } from '@react-three/drei';
import * as THREE from 'three';
let frames = 0;
function Box() { const r = useRef(); useFrame((s, d) => { r.current.rotation.y += d; frames++; }); return <RoundedBox ref={r} args={[1.4, 1.4, 1.4]} radius={0.15} position={[-1.6, 0, 0]}><meshStandardMaterial color="orange" metalness={0.4} roughness={0.3} /></RoundedBox>; }
export default function App() {
  React.useEffect(() => { setTimeout(() => __lpReport(`CHECK fiber canvas ${document.querySelectorAll('canvas').length} html ${document.querySelector('.note')?.textContent} moves ${frames > 2} three ${THREE.REVISION}`), 3000); }, []);
  return <div style={{ height: '100vh', background: '#101020' }}><Canvas camera={{ position: [0, 1, 6] }} shadows>
    <ambientLight intensity={0.5} /><directionalLight position={[5, 5, 5]} castShadow /><Box />
    <Float><Sphere args={[0.8, 48, 48]} position={[1.6, 0, 0]}><MeshDistortMaterial color="#8844ff" distort={0.4} speed={2} /></Sphere></Float>
    <Text position={[0, 1.8, 0]} fontSize={0.6} color="white">Hello drei</Text><Html position={[0, -1.5, 0]}><div className="note" style={{ color: 'white' }}>note</div></Html>
    <Stars count={800} /><Environment preset="city" /><ContactShadows position={[0, -1.1, 0]} /><OrbitControls /></Canvas></div>;
}
