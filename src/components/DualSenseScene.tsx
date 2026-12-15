import React, { useEffect, useRef } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import {
  AudioTelemetry,
  ControllerState,
  formatSignedPct,
  stickToPercent,
  triggerToPercent,
} from "../types";

interface DualSenseSceneProps {
  controller: ControllerState;
  telemetry: AudioTelemetry;
  audioActive: boolean;
}

interface ProceduralRig {
  root: THREE.Group;
  leftStickPivot: THREE.Group;
  rightStickPivot: THREE.Group;
  l2Mesh: THREE.Mesh;
  r2Mesh: THREE.Mesh;
  l1Mesh: THREE.Mesh;
  r1Mesh: THREE.Mesh;
  touchpadMesh: THREE.Mesh;
  lightbarLeft: THREE.MeshStandardMaterial;
  lightbarRight: THREE.MeshStandardMaterial;
  dpadUp: THREE.Mesh;
  dpadDown: THREE.Mesh;
  dpadLeft: THREE.Mesh;
  dpadRight: THREE.Mesh;
  btnSquare: THREE.Mesh;
  btnCross: THREE.Mesh;
  btnCircle: THREE.Mesh;
  btnTriangle: THREE.Mesh;
  btnCreate: THREE.Mesh;
  btnOptions: THREE.Mesh;
  btnPs: THREE.Mesh;
  btnMute: THREE.Mesh;
  leftHaloMat: THREE.MeshBasicMaterial;
  rightHaloMat: THREE.MeshBasicMaterial;
  leftHaloMesh: THREE.Mesh;
  rightHaloMesh: THREE.Mesh;
}

const DEFAULT_CAM_POS = new THREE.Vector3(0, 2.55, 3.65);
const DEFAULT_CAM_TARGET = new THREE.Vector3(0, -0.1, 0);

function createProceduralDualSense(): ProceduralRig {
  const root = new THREE.Group();

  // Materials — matte ceramic white shell, satin graphite core, dark rubber grips
  const whiteShellMat = new THREE.MeshStandardMaterial({
    color: 0xeaeef3,
    roughness: 0.34,
    metalness: 0.06,
  });
  const blackCoreMat = new THREE.MeshStandardMaterial({
    color: 0x16181e,
    roughness: 0.52,
    metalness: 0.14,
  });
  const rubberStickMat = new THREE.MeshStandardMaterial({
    color: 0x1e2128,
    roughness: 0.78,
    metalness: 0.05,
  });
  const triggerMat = new THREE.MeshStandardMaterial({
    color: 0x22262f,
    roughness: 0.42,
    metalness: 0.18,
  });
  const touchpadMat = new THREE.MeshStandardMaterial({
    color: 0xf1f4f8,
    roughness: 0.28,
    metalness: 0.04,
  });

  const makeButtonMat = (baseHex: number) =>
    new THREE.MeshStandardMaterial({
      color: baseHex,
      roughness: 0.25,
      metalness: 0.12,
      emissive: new THREE.Color(0x000000),
      emissiveIntensity: 0,
    });

  // 1. Central black lower chassis bridge
  const centerBridge = new THREE.Mesh(
    new THREE.BoxGeometry(2.15, 0.52, 1.38),
    blackCoreMat
  );
  centerBridge.position.set(0, -0.02, 0.14);
  root.add(centerBridge);

  // Sculpted upper white faceplates (left & right wings)
  const leftBody = new THREE.Mesh(
    new THREE.CylinderGeometry(0.76, 0.72, 0.56, 36),
    whiteShellMat
  );
  leftBody.position.set(-1.32, 0.02, -0.12);
  leftBody.scale.set(1.06, 1, 1.02);
  root.add(leftBody);

  const rightBody = new THREE.Mesh(
    new THREE.CylinderGeometry(0.76, 0.72, 0.56, 36),
    whiteShellMat
  );
  rightBody.position.set(1.32, 0.02, -0.12);
  rightBody.scale.set(1.06, 1, 1.02);
  root.add(rightBody);

  // Upper connecting bridge (white lip behind touchpad)
  const topBridge = new THREE.Mesh(
    new THREE.BoxGeometry(2.2, 0.48, 0.62),
    whiteShellMat
  );
  topBridge.position.set(0, 0.04, -0.52);
  root.add(topBridge);

  // 2. Iconic DualSense angled grips (two-tone white outer + black inner trim)
  const buildGrip = (side: -1 | 1) => {
    const gripGroup = new THREE.Group();
    const outerGrip = new THREE.Mesh(
      new THREE.CapsuleGeometry(0.37, 1.25, 16, 28),
      whiteShellMat
    );
    outerGrip.rotation.x = Math.PI * 0.43;
    outerGrip.rotation.z = side * -0.26;
    outerGrip.position.set(side * 1.66, -0.26, 0.88);
    gripGroup.add(outerGrip);

    const innerTrim = new THREE.Mesh(
      new THREE.CapsuleGeometry(0.32, 0.85, 12, 20),
      blackCoreMat
    );
    innerTrim.rotation.x = Math.PI * 0.44;
    innerTrim.rotation.z = side * -0.22;
    innerTrim.position.set(side * 1.44, -0.30, 0.62);
    gripGroup.add(innerTrim);

    return gripGroup;
  };
  root.add(buildGrip(-1));
  root.add(buildGrip(1));

  // 3. Haptic VCM grip glow halos (pulsing with audio out_peak)
  const leftHaloMat = new THREE.MeshBasicMaterial({
    color: 0xff5a1f,
    transparent: true,
    opacity: 0.0,
    blending: THREE.AdditiveBlending,
    depthWrite: false,
  });
  const rightHaloMat = new THREE.MeshBasicMaterial({
    color: 0xff5a1f,
    transparent: true,
    opacity: 0.0,
    blending: THREE.AdditiveBlending,
    depthWrite: false,
  });

  const haloGeo = new THREE.TorusGeometry(0.45, 0.032, 12, 40);
  const leftHaloMesh = new THREE.Mesh(haloGeo, leftHaloMat);
  leftHaloMesh.position.set(-1.72, -0.24, 0.96);
  leftHaloMesh.rotation.set(Math.PI * 0.14, 0.25, 0.24);
  root.add(leftHaloMesh);

  const rightHaloMesh = new THREE.Mesh(haloGeo, rightHaloMat);
  rightHaloMesh.position.set(1.72, -0.24, 0.96);
  rightHaloMesh.rotation.set(Math.PI * 0.14, -0.25, -0.24);
  root.add(rightHaloMesh);

  // 4. Touchpad + Lightbar strips
  const touchpadMesh = new THREE.Mesh(
    new THREE.BoxGeometry(1.36, 0.12, 0.84),
    touchpadMat
  );
  touchpadMesh.position.set(0, 0.29, -0.34);
  root.add(touchpadMesh);

  const lightbarLeft = new THREE.MeshStandardMaterial({
    color: 0x38bdf8,
    emissive: new THREE.Color(0x38bdf8),
    emissiveIntensity: 0.35,
    roughness: 0.2,
  });
  const lightbarRight = new THREE.MeshStandardMaterial({
    color: 0x38bdf8,
    emissive: new THREE.Color(0x38bdf8),
    emissiveIntensity: 0.35,
    roughness: 0.2,
  });

  const barGeo = new THREE.BoxGeometry(0.045, 0.06, 0.82);
  const lbL = new THREE.Mesh(barGeo, lightbarLeft);
  lbL.position.set(-0.71, 0.31, -0.34);
  lbL.rotation.y = 0.06;
  root.add(lbL);

  const lbR = new THREE.Mesh(barGeo, lightbarRight);
  lbR.position.set(0.71, 0.31, -0.34);
  lbR.rotation.y = -0.06;
  root.add(lbR);

  // 5. Analog sticks (L & R with gimbal pivots)
  const buildStick = (x: number) => {
    const well = new THREE.Mesh(
      new THREE.CylinderGeometry(0.32, 0.34, 0.08, 28),
      blackCoreMat
    );
    well.position.set(x, 0.24, 0.36);
    root.add(well);

    const pivot = new THREE.Group();
    pivot.position.set(x, 0.22, 0.36);

    const stem = new THREE.Mesh(
      new THREE.CylinderGeometry(0.11, 0.14, 0.26, 20),
      blackCoreMat
    );
    stem.position.y = 0.13;
    pivot.add(stem);

    const cap = new THREE.Mesh(
      new THREE.CylinderGeometry(0.27, 0.24, 0.11, 28),
      rubberStickMat
    );
    cap.position.y = 0.27;
    pivot.add(cap);

    const rim = new THREE.Mesh(
      new THREE.TorusGeometry(0.245, 0.025, 10, 28),
      makeButtonMat(0x2c313c)
    );
    rim.rotation.x = Math.PI / 2;
    rim.position.y = 0.32;
    pivot.add(rim);

    root.add(pivot);
    return pivot;
  };
  const leftStickPivot = buildStick(-0.66);
  const rightStickPivot = buildStick(0.66);

  // 6. Shoulder bumpers (L1/R1) & Analog Triggers (L2/R2)
  const bumperGeo = new THREE.BoxGeometry(0.74, 0.16, 0.24);
  const l1Mesh = new THREE.Mesh(bumperGeo, makeButtonMat(0x1e222b));
  l1Mesh.position.set(-1.32, 0.22, -0.84);
  l1Mesh.rotation.y = 0.12;
  root.add(l1Mesh);

  const r1Mesh = new THREE.Mesh(bumperGeo, makeButtonMat(0x1e222b));
  r1Mesh.position.set(1.32, 0.22, -0.84);
  r1Mesh.rotation.y = -0.12;
  root.add(r1Mesh);

  const triggerGeo = new THREE.BoxGeometry(0.66, 0.34, 0.30);
  const l2Mesh = new THREE.Mesh(triggerGeo, triggerMat.clone());
  l2Mesh.position.set(-1.32, -0.05, -0.96);
  l2Mesh.rotation.x = 0.35;
  l2Mesh.rotation.y = 0.12;
  root.add(l2Mesh);

  const r2Mesh = new THREE.Mesh(triggerGeo, triggerMat.clone());
  r2Mesh.position.set(1.32, -0.05, -0.96);
  r2Mesh.rotation.x = 0.35;
  r2Mesh.rotation.y = -0.12;
  root.add(r2Mesh);

  // 7. 4-segment D-pad (left cluster)
  const dpadCenter = new THREE.Vector3(-1.36, 0.32, -0.14);
  const dpadGeoX = new THREE.BoxGeometry(0.24, 0.08, 0.17);
  const dpadGeoZ = new THREE.BoxGeometry(0.17, 0.08, 0.24);

  const dpadUp = new THREE.Mesh(dpadGeoZ, makeButtonMat(0xdce2ea));
  dpadUp.position.set(dpadCenter.x, dpadCenter.y, dpadCenter.z - 0.21);
  root.add(dpadUp);

  const dpadDown = new THREE.Mesh(dpadGeoZ, makeButtonMat(0xdce2ea));
  dpadDown.position.set(dpadCenter.x, dpadCenter.y, dpadCenter.z + 0.21);
  root.add(dpadDown);

  const dpadLeft = new THREE.Mesh(dpadGeoX, makeButtonMat(0xdce2ea));
  dpadLeft.position.set(dpadCenter.x - 0.21, dpadCenter.y, dpadCenter.z);
  root.add(dpadLeft);

  const dpadRight = new THREE.Mesh(dpadGeoX, makeButtonMat(0xdce2ea));
  dpadRight.position.set(dpadCenter.x + 0.21, dpadCenter.y, dpadCenter.z);
  root.add(dpadRight);

  // 8. 4 Face Buttons (Square, Cross, Circle, Triangle)
  const faceCenter = new THREE.Vector3(1.36, 0.32, -0.14);
  const btnGeo = new THREE.CylinderGeometry(0.135, 0.145, 0.09, 24);

  const btnTriangle = new THREE.Mesh(btnGeo, makeButtonMat(0xe2e7ee));
  btnTriangle.position.set(faceCenter.x, faceCenter.y, faceCenter.z - 0.28);
  root.add(btnTriangle);

  const btnCross = new THREE.Mesh(btnGeo, makeButtonMat(0xe2e7ee));
  btnCross.position.set(faceCenter.x, faceCenter.y, faceCenter.z + 0.28);
  root.add(btnCross);

  const btnSquare = new THREE.Mesh(btnGeo, makeButtonMat(0xe2e7ee));
  btnSquare.position.set(faceCenter.x - 0.28, faceCenter.y, faceCenter.z);
  root.add(btnSquare);

  const btnCircle = new THREE.Mesh(btnGeo, makeButtonMat(0xe2e7ee));
  btnCircle.position.set(faceCenter.x + 0.28, faceCenter.y, faceCenter.z);
  root.add(btnCircle);

  // 9. Utility Buttons: Create, Options, PS, Mute
  const pillGeo = new THREE.BoxGeometry(0.09, 0.07, 0.22);
  const btnCreate = new THREE.Mesh(pillGeo, makeButtonMat(0xd7dde6));
  btnCreate.position.set(-0.92, 0.32, -0.52);
  btnCreate.rotation.y = 0.25;
  root.add(btnCreate);

  const btnOptions = new THREE.Mesh(pillGeo, makeButtonMat(0xd7dde6));
  btnOptions.position.set(0.92, 0.32, -0.52);
  btnOptions.rotation.y = -0.25;
  root.add(btnOptions);

  const btnPs = new THREE.Mesh(
    new THREE.CylinderGeometry(0.11, 0.11, 0.07, 20),
    makeButtonMat(0x232730)
  );
  btnPs.position.set(0, 0.29, 0.36);
  root.add(btnPs);

  const btnMute = new THREE.Mesh(
    new THREE.BoxGeometry(0.22, 0.05, 0.07),
    makeButtonMat(0x2a2f3a)
  );
  btnMute.position.set(0, 0.28, 0.62);
  root.add(btnMute);

  // Subtle forward ergonomic tilt
  root.rotation.x = 0.14;

  return {
    root,
    leftStickPivot,
    rightStickPivot,
    l2Mesh,
    r2Mesh,
    l1Mesh,
    r1Mesh,
    touchpadMesh,
    lightbarLeft,
    lightbarRight,
    dpadUp,
    dpadDown,
    dpadLeft,
    dpadRight,
    btnSquare,
    btnCross,
    btnCircle,
    btnTriangle,
    btnCreate,
    btnOptions,
    btnPs,
    btnMute,
    leftHaloMat,
    rightHaloMat,
    leftHaloMesh,
    rightHaloMesh,
  };
}

function setButtonVisual(
  mesh: THREE.Mesh,
  pressed: boolean,
  baseY: number,
  accentHex: number,
  pressDepth = 0.045
) {
  const targetY = pressed ? baseY - pressDepth : baseY;
  mesh.position.y += (targetY - mesh.position.y) * 0.38;
  const mat = mesh.material as THREE.MeshStandardMaterial;
  if (pressed) {
    mat.emissive.setHex(accentHex);
    mat.emissiveIntensity = 1.15;
  } else {
    mat.emissiveIntensity += (0 - mat.emissiveIntensity) * 0.25;
  }
}

export const DualSenseScene: React.FC<DualSenseSceneProps> = ({
  controller,
  telemetry,
  audioActive,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const controllerRef = useRef<ControllerState>(controller);
  const telemetryRef = useRef<AudioTelemetry>(telemetry);
  const audioActiveRef = useRef<boolean>(audioActive);

  controllerRef.current = controller;
  telemetryRef.current = telemetry;
  audioActiveRef.current = audioActive;

  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    const scene = new THREE.Scene();

    const camera = new THREE.PerspectiveCamera(
      36,
      container.clientWidth / Math.max(1, container.clientHeight),
      0.1,
      50
    );
    camera.position.copy(DEFAULT_CAM_POS);

    const renderer = new THREE.WebGLRenderer({
      antialias: true,
      alpha: true,
      powerPreference: "high-performance",
    });
    renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    renderer.setSize(container.clientWidth, container.clientHeight);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.08;
    container.appendChild(renderer.domElement);

    // Subtle studio environment reflections
    const pmrem = new THREE.PMREMGenerator(renderer);
    const envTex = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
    scene.environment = envTex;

    // 3-point industrial studio lighting
    const keyLight = new THREE.DirectionalLight(0xffffff, 1.55);
    keyLight.position.set(3.5, 5.5, 4.0);
    scene.add(keyLight);

    const fillLight = new THREE.DirectionalLight(0x94b8ff, 0.65);
    fillLight.position.set(-4.5, 2.2, 2.5);
    scene.add(fillLight);

    const rimLight = new THREE.DirectionalLight(0xff8a4c, 0.75);
    rimLight.position.set(0.0, 3.0, -4.5);
    scene.add(rimLight);

    const ambient = new THREE.AmbientLight(0xdbe4f0, 0.32);
    scene.add(ambient);

    // Subtle technical reference floor ring
    const floorRing = new THREE.Mesh(
      new THREE.RingGeometry(2.35, 2.38, 96),
      new THREE.MeshBasicMaterial({
        color: 0xffffff,
        transparent: true,
        opacity: 0.07,
        side: THREE.DoubleSide,
      })
    );
    floorRing.rotation.x = -Math.PI / 2;
    floorRing.position.y = -1.18;
    scene.add(floorRing);

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.07;
    controls.enablePan = false;
    controls.minDistance = 2.4;
    controls.maxDistance = 7.2;
    controls.target.copy(DEFAULT_CAM_TARGET);
    controls.update();

    let resettingCamera = false;
    const handleDoubleClick = () => {
      resettingCamera = true;
    };
    renderer.domElement.addEventListener("dblclick", handleDoubleClick);

    // Load optional /models/dualsense.glb; fall back cleanly to procedural DualSense rig.
    let proceduralRig: ProceduralRig | null = null;
    let gltfRoot: THREE.Object3D | null = null;
    let disposed = false;

    const mountProcedural = () => {
      if (disposed || proceduralRig || gltfRoot) return;
      proceduralRig = createProceduralDualSense();
      scene.add(proceduralRig.root);
    };

    const loader = new GLTFLoader();
    fetch("/models/dualsense.glb", { method: "HEAD" })
      .then((res) => {
        if (!res.ok) {
          throw new Error("GLB not present");
        }
        loader.load(
          "/models/dualsense.glb",
          (gltf) => {
            if (disposed) return;
            gltfRoot = gltf.scene;
            const box = new THREE.Box3().setFromObject(gltfRoot);
            const size = box.getSize(new THREE.Vector3());
            const maxDim = Math.max(size.x, size.y, size.z, 0.001);
            const scale = 3.8 / maxDim;
            gltfRoot.scale.setScalar(scale);
            const center = box.getCenter(new THREE.Vector3());
            gltfRoot.position.sub(center.multiplyScalar(scale));
            scene.add(gltfRoot);
          },
          undefined,
          () => mountProcedural()
        );
      })
      .catch(() => mountProcedural());

    const handleResize = () => {
      if (!container) return;
      const w = container.clientWidth;
      const h = Math.max(1, container.clientHeight);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    };
    const resizeObserver = new ResizeObserver(handleResize);
    resizeObserver.observe(container);

    let smoothedPeak = 0;
    let rafId = 0;

    const animate = () => {
      rafId = requestAnimationFrame(animate);

      if (resettingCamera) {
        camera.position.lerp(DEFAULT_CAM_POS, 0.12);
        controls.target.lerp(DEFAULT_CAM_TARGET, 0.12);
        if (
          camera.position.distanceTo(DEFAULT_CAM_POS) < 0.015 &&
          controls.target.distanceTo(DEFAULT_CAM_TARGET) < 0.015
        ) {
          camera.position.copy(DEFAULT_CAM_POS);
          controls.target.copy(DEFAULT_CAM_TARGET);
          resettingCamera = false;
        }
      }
      controls.update();

      const c = controllerRef.current;
      const t = telemetryRef.current;
      const targetPeak = audioActiveRef.current ? Math.min(1, t.out_peak * 1.45) : 0;
      smoothedPeak += (targetPeak - smoothedPeak) * (targetPeak > smoothedPeak ? 0.35 : 0.12);

      if (proceduralRig) {
        // 1. Analog sticks tilt + L3/R3 depression
        const lx = (c.lx - 128) / 127.5;
        const ly = (c.ly - 128) / 127.5;
        const rx = (c.rx - 128) / 127.5;
        const ry = (c.ry - 128) / 127.5;

        const maxTilt = 0.44;
        proceduralRig.leftStickPivot.rotation.z = -lx * maxTilt;
        proceduralRig.leftStickPivot.rotation.x = ly * maxTilt;
        proceduralRig.leftStickPivot.position.y +=
          ((c.l3 ? 0.175 : 0.22) - proceduralRig.leftStickPivot.position.y) * 0.35;

        proceduralRig.rightStickPivot.rotation.z = -rx * maxTilt;
        proceduralRig.rightStickPivot.rotation.x = ry * maxTilt;
        proceduralRig.rightStickPivot.position.y +=
          ((c.r3 ? 0.175 : 0.22) - proceduralRig.rightStickPivot.position.y) * 0.35;

        // 2. L2 / R2 analog trigger travel
        const l2Norm = c.l2 / 255;
        const r2Norm = c.r2 / 255;
        proceduralRig.l2Mesh.rotation.x = 0.35 + l2Norm * 0.52;
        proceduralRig.l2Mesh.position.z = -0.96 + l2Norm * 0.12;
        const l2Mat = proceduralRig.l2Mesh.material as THREE.MeshStandardMaterial;
        l2Mat.emissive.setHex(0xff5a1f);
        l2Mat.emissiveIntensity = l2Norm * 0.85;

        proceduralRig.r2Mesh.rotation.x = 0.35 + r2Norm * 0.52;
        proceduralRig.r2Mesh.position.z = -0.96 + r2Norm * 0.12;
        const r2Mat = proceduralRig.r2Mesh.material as THREE.MeshStandardMaterial;
        r2Mat.emissive.setHex(0xff5a1f);
        r2Mat.emissiveIntensity = r2Norm * 0.85;

        // 3. L1 / R1 bumpers
        setButtonVisual(proceduralRig.l1Mesh, c.l1, 0.22, 0xff5a1f, 0.04);
        setButtonVisual(proceduralRig.r1Mesh, c.r1, 0.22, 0xff5a1f, 0.04);

        // 4. D-pad (0=N, 1=NE, 2=E, 3=SE, 4=S, 5=SW, 6=W, 7=NW, 8=center)
        const dUp = c.dpad === 0 || c.dpad === 1 || c.dpad === 7;
        const dRight = c.dpad === 1 || c.dpad === 2 || c.dpad === 3;
        const dDown = c.dpad === 3 || c.dpad === 4 || c.dpad === 5;
        const dLeft = c.dpad === 5 || c.dpad === 6 || c.dpad === 7;

        setButtonVisual(proceduralRig.dpadUp, dUp, 0.32, 0x38bdf8, 0.035);
        setButtonVisual(proceduralRig.dpadDown, dDown, 0.32, 0x38bdf8, 0.035);
        setButtonVisual(proceduralRig.dpadLeft, dLeft, 0.32, 0x38bdf8, 0.035);
        setButtonVisual(proceduralRig.dpadRight, dRight, 0.32, 0x38bdf8, 0.035);

        // 5. Face buttons
        setButtonVisual(proceduralRig.btnSquare, c.square, 0.32, 0xf472b6, 0.04);
        setButtonVisual(proceduralRig.btnCross, c.cross, 0.32, 0x60a5fa, 0.04);
        setButtonVisual(proceduralRig.btnCircle, c.circle, 0.32, 0xf87171, 0.04);
        setButtonVisual(proceduralRig.btnTriangle, c.triangle, 0.32, 0x34d399, 0.04);

        // 6. Utility buttons & Touchpad
        setButtonVisual(proceduralRig.btnCreate, c.create, 0.32, 0xffffff, 0.03);
        setButtonVisual(proceduralRig.btnOptions, c.options, 0.32, 0xffffff, 0.03);
        setButtonVisual(proceduralRig.btnPs, c.ps, 0.29, 0x38bdf8, 0.03);
        setButtonVisual(proceduralRig.btnMute, c.mute, 0.28, 0xf59e0b, 0.025);

        proceduralRig.touchpadMesh.position.y +=
          ((c.touchpad ? 0.255 : 0.29) - proceduralRig.touchpadMesh.position.y) * 0.35;

        const barColor = c.touchpad
          ? 0xff5a1f
          : c.connected
          ? 0x38bdf8
          : 0x3f4756;
        const barIntensity = c.touchpad ? 1.8 : c.connected ? 0.85 : 0.15;
        proceduralRig.lightbarLeft.color.setHex(barColor);
        proceduralRig.lightbarLeft.emissive.setHex(barColor);
        proceduralRig.lightbarLeft.emissiveIntensity = barIntensity;
        proceduralRig.lightbarRight.color.setHex(barColor);
        proceduralRig.lightbarRight.emissive.setHex(barColor);
        proceduralRig.lightbarRight.emissiveIntensity = barIntensity;

        // 7. VCM grip haptic glow pulse
        proceduralRig.leftHaloMat.opacity = smoothedPeak * 0.82;
        proceduralRig.rightHaloMat.opacity = smoothedPeak * 0.82;
        const haloScale = 1.0 + smoothedPeak * 0.18;
        proceduralRig.leftHaloMesh.scale.setScalar(haloScale);
        proceduralRig.rightHaloMesh.scale.setScalar(haloScale);

        // Subtle micro-vibration on chassis proportional to out_peak
        if (smoothedPeak > 0.02) {
          const jitter = smoothedPeak * 0.012;
          proceduralRig.root.position.x = (Math.random() - 0.5) * jitter;
          proceduralRig.root.position.y = (Math.random() - 0.5) * jitter;
        } else {
          proceduralRig.root.position.x *= 0.7;
          proceduralRig.root.position.y *= 0.7;
        }
      }

      renderer.render(scene, camera);
    };

    animate();

    return () => {
      disposed = true;
      cancelAnimationFrame(rafId);
      resizeObserver.disconnect();
      renderer.domElement.removeEventListener("dblclick", handleDoubleClick);
      controls.dispose();
      pmrem.dispose();
      envTex.dispose();
      renderer.dispose();
      if (renderer.domElement.parentNode === container) {
        container.removeChild(renderer.domElement);
      }
    };
  }, []);

  const lxPct = stickToPercent(controller.lx);
  const lyPct = stickToPercent(controller.ly);
  const rxPct = stickToPercent(controller.rx);
  const ryPct = stickToPercent(controller.ry);
  const l2Pct = triggerToPercent(controller.l2);
  const r2Pct = triggerToPercent(controller.r2);

  const lDrift = Math.abs(lxPct) >= 5 || Math.abs(lyPct) >= 5;
  const rDrift = Math.abs(rxPct) >= 5 || Math.abs(ryPct) >= 5;

  return (
    <div className="relative h-full w-full flex flex-col bg-[radial-gradient(ellipse_at_50%_42%,_rgba(32,38,50,0.42)_0%,_rgba(9,10,12,1)_72%)]">
      {/* Top minimal hardware header overlay */}
      <div className="pointer-events-none absolute top-5 left-6 right-6 z-10 flex items-center justify-between">
        <div className="flex items-center gap-3">
          <div className="flex items-center gap-2">
            <span className="inline-block h-2 w-2 rounded-full bg-[#FF5A1F]" />
            <span className="font-mono text-xs font-semibold tracking-[0.22em] text-white/90">
              DSWIRE
            </span>
          </div>
          <span className="h-3 w-px bg-white/10" />
          <span className="font-mono text-[10px] tracking-[0.16em] text-white/40 uppercase">
            USB WIRED HAPTICS STAGE
          </span>
        </div>

        <span className="font-mono text-[10px] tracking-wider text-white/30">
          拖拽旋转 · 滚轮缩放 · 双击复位
        </span>
      </div>

      {/* Three.js WebGL Mount */}
      <div ref={mountRef} className="flex-1 w-full h-full cursor-grab active:cursor-grabbing" />

      {/* Bottom minimalist status capsule */}
      <div className="pointer-events-none absolute bottom-5 left-6 right-6 z-10 flex justify-center">
        <div className="pointer-events-auto flex items-center gap-4 rounded-full border border-white/10 bg-[#111318]/85 px-4 py-2 backdrop-blur-md shadow-[0_8px_30px_rgba(0,0,0,0.55)]">
          {/* Connection status LED */}
          <div className="flex items-center gap-2">
            <span
              className={`h-2 w-2 rounded-full ${
                controller.connected
                  ? "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]"
                  : "bg-amber-400/70 animate-pulse"
              }`}
            />
            <span className="text-xs font-medium text-white/85 whitespace-nowrap">
              {controller.connected
                ? `有线已连接 · ${controller.device_name ?? "DualSense"}`
                : "等待有线 DualSense 接入"}
            </span>
          </div>

          <span className="h-3.5 w-px bg-white/10" />

          {/* Analog Stick & Trigger live readouts (drift inspection) */}
          <div className="flex items-center gap-3.5 font-mono text-[11px] tabular-nums">
            <div className="flex items-center gap-1.5">
              <span className="text-white/35">LS</span>
              <span className={lDrift ? "text-[#FF5A1F]" : "text-white/75"}>
                {formatSignedPct(lxPct)},{formatSignedPct(lyPct)}
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="text-white/35">RS</span>
              <span className={rDrift ? "text-[#FF5A1F]" : "text-white/75"}>
                {formatSignedPct(rxPct)},{formatSignedPct(ryPct)}
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="text-white/35">L2</span>
              <span className={l2Pct > 0 ? "text-sky-400" : "text-white/75"}>
                {String(l2Pct).padStart(3, " ")}%
              </span>
            </div>
            <div className="flex items-center gap-1.5">
              <span className="text-white/35">R2</span>
              <span className={r2Pct > 0 ? "text-sky-400" : "text-white/75"}>
                {String(r2Pct).padStart(3, " ")}%
              </span>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
};
