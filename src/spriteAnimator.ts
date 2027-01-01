import type {
  FacingDirection,
  PetState,
  SpriteManifest,
  SpriteSheetEntry,
} from "./types";

export const LOGICAL_SIZE = 260;

interface LoadedSprite {
  image: HTMLImageElement;
  meta: SpriteSheetEntry;
}

export interface RenderParams {
  state: PetState;
  timeSec: number;
  facing: FacingDirection;
  amplitude: number; // 0.0 - 1.0 for lip-sync in TALKING state
  petSkin?: string;
  petAccessory?: string;
}

interface SkinPalette {
  accent: string;
  accentRgb: string;
  hoodieFill: string;
  hoodieStroke: string;
  headFill: string;
  earInner: string;
  realistic?: {
    furMain: string;
    furShadow: string;
    furLight: string;
    stripeColor?: string;
    patchDark?: string;
    patchWarm?: string;
    eyeIris: string;
    noseColor: string;
    pawTip: string;
    laptopLid: string;
    laptopLidEdge: string;
    laptopBase: string;
    laptopScreenBg: string;
  };
}

const SKIN_PALETTES: Record<string, SkinPalette> = {
  classic: {
    accent: "#00e5ff",
    accentRgb: "0, 229, 255",
    hoodieFill: "#161b26",
    hoodieStroke: "#293548",
    headFill: "#0f141e",
    earInner: "#1e293b",
  },
  "neon-pink": {
    accent: "#f472b6",
    accentRgb: "244, 114, 182",
    hoodieFill: "#251433",
    hoodieStroke: "#5b21b6",
    headFill: "#190d24",
    earInner: "#3b1752",
  },
  "emerald-hacker": {
    accent: "#34d399",
    accentRgb: "52, 211, 153",
    hoodieFill: "#0d241c",
    hoodieStroke: "#065f46",
    headFill: "#081913",
    earInner: "#134e4a",
  },
  "gold-dev": {
    accent: "#fbbf24",
    accentRgb: "251, 191, 36",
    hoodieFill: "#261d0f",
    hoodieStroke: "#92400e",
    headFill: "#1a130a",
    earInner: "#451a03",
  },
  "orange-tabby": {
    accent: "#e5a93c",
    accentRgb: "229, 169, 60",
    hoodieFill: "#c96f2e",
    hoodieStroke: "#8f491a",
    headFill: "#d97b34",
    earInner: "#f2a9a9",
    realistic: {
      furMain: "#d97b34",
      furShadow: "#a9561e",
      furLight: "#f9e8d2",
      stripeColor: "#9c4a16",
      eyeIris: "#7ab648",
      noseColor: "#e68a8a",
      pawTip: "#f9e8d2",
      laptopLid: "#4b5058",
      laptopLidEdge: "#7c838e",
      laptopBase: "#353940",
      laptopScreenBg: "#11161f",
    },
  },
  "british-shorthair": {
    accent: "#d9822b",
    accentRgb: "217, 130, 43",
    hoodieFill: "#697582",
    hoodieStroke: "#4b5563",
    headFill: "#7c8997",
    earInner: "#d49fa5",
    realistic: {
      furMain: "#7c8997",
      furShadow: "#57626e",
      furLight: "#cbd5e1",
      eyeIris: "#d9822b",
      noseColor: "#525b66",
      pawTip: "#9aa5b1",
      laptopLid: "#b8c0c8",
      laptopLidEdge: "#e2e8f0",
      laptopBase: "#8e97a2",
      laptopScreenBg: "#12161d",
    },
  },
  calico: {
    accent: "#4cc38a",
    accentRgb: "76, 195, 138",
    hoodieFill: "#ebe5dc",
    hoodieStroke: "#b8afa3",
    headFill: "#f4efe6",
    earInner: "#f3aeb6",
    realistic: {
      furMain: "#f4efe6",
      furShadow: "#d8cfc2",
      furLight: "#ffffff",
      patchWarm: "#d97b34",
      patchDark: "#2b2a2f",
      eyeIris: "#6aa84f",
      noseColor: "#ea959b",
      pawTip: "#ffffff",
      laptopLid: "#2c2e33",
      laptopLidEdge: "#565a64",
      laptopBase: "#1e2024",
      laptopScreenBg: "#10141c",
    },
  },
  tuxedo: {
    accent: "#84cc16",
    accentRgb: "132, 204, 22",
    hoodieFill: "#1d1f24",
    hoodieStroke: "#383c46",
    headFill: "#202228",
    earInner: "#d99ca4",
    realistic: {
      furMain: "#202228",
      furShadow: "#121317",
      furLight: "#f4f4f5",
      eyeIris: "#94c93d",
      noseColor: "#e89ca5",
      pawTip: "#f4f4f5",
      laptopLid: "#aeb6bf",
      laptopLidEdge: "#dfe5ec",
      laptopBase: "#858e99",
      laptopScreenBg: "#12151c",
    },
  },
};

function getSkinPalette(skin?: string): SkinPalette {
  return (skin && SKIN_PALETTES[skin]) || SKIN_PALETTES.classic!;
}

function loadImage(src: string): Promise<HTMLImageElement | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

export class SpriteAnimator {
  private sprites = new Map<PetState, LoadedSprite>();
  private manifest: SpriteManifest | null = null;

  async preload(): Promise<void> {
    try {
      const response = await fetch("/sprites/sprites.json");
      if (!response.ok) return;
      this.manifest = (await response.json()) as SpriteManifest;

      const entries = Object.entries(this.manifest.states) as [
        PetState,
        SpriteSheetEntry,
      ][];

      await Promise.all(
        entries.map(async ([state, meta]) => {
          const img = await loadImage(`/sprites/${meta.file}`);
          if (img && img.naturalWidth >= meta.frameWidth) {
            this.sprites.set(state, { image: img, meta });
          }
        }),
      );
    } catch {
      // Fallback gracefully to procedural Canvas 2D renderer when sprite sheets are absent
    }
  }

  getTargetFps(state: PetState): number {
    const loaded = this.sprites.get(state);
    if (loaded) {
      return loaded.meta.fps;
    }
    switch (state) {
      case "sleep":
        return 12;
      case "idle":
        return 24;
      case "working":
        return 30;
      case "talking":
      case "dragging":
        return 45;
    }
  }

  render(ctx: CanvasRenderingContext2D, params: RenderParams): void {
    ctx.clearRect(0, 0, LOGICAL_SIZE, LOGICAL_SIZE);

    const loaded = this.sprites.get(params.state);
    if (loaded) {
      this.renderSpriteSheet(ctx, loaded, params);
      return;
    }

    this.renderProceduralDarkdev(ctx, params);
  }

  private renderSpriteSheet(
    ctx: CanvasRenderingContext2D,
    loaded: LoadedSprite,
    params: RenderParams,
  ): void {
    const { image, meta } = loaded;
    let frameIndex: number;

    if (params.state === "talking" && params.amplitude > 0.01) {
      frameIndex = Math.min(
        meta.frameCount - 1,
        Math.floor(params.amplitude * meta.frameCount),
      );
    } else {
      frameIndex = Math.floor(params.timeSec * meta.fps) % meta.frameCount;
    }

    const sx = frameIndex * meta.frameWidth;

    ctx.save();
    if (params.facing === "left") {
      ctx.translate(LOGICAL_SIZE, 0);
      ctx.scale(-1, 1);
    }
    ctx.drawImage(
      image,
      sx,
      0,
      meta.frameWidth,
      meta.frameHeight,
      0,
      0,
      LOGICAL_SIZE,
      LOGICAL_SIZE,
    );
    ctx.restore();
  }

  private renderProceduralDarkdev(
    ctx: CanvasRenderingContext2D,
    params: RenderParams,
  ): void {
    const palette = getSkinPalette(params.petSkin);
    if (palette.realistic) {
      this.renderRealisticCat(ctx, params, palette);
      return;
    }
    const { state, timeSec, facing, amplitude, petAccessory } = params;
    const cx = LOGICAL_SIZE / 2;
    const isSleep = state === "sleep";
    const isWorking = state === "working";
    const isTalking = state === "talking";
    const isDragging = state === "dragging";

    const bob = isSleep
      ? Math.sin(timeSec * 1.4) * 1.5
      : isDragging
        ? Math.sin(timeSec * 14) * 2.5
        : isWorking
          ? Math.sin(timeSec * 6) * 1.8
          : Math.sin(timeSec * 2.4) * 4;

    const cy = (isSleep ? 146 : 132) + bob;

    ctx.save();
    if (facing === "left") {
      ctx.translate(LOGICAL_SIZE, 0);
      ctx.scale(-1, 1);
    }

    // Holographic aura under Darkdev
    const auraAlpha = isSleep ? 0.14 : isWorking ? 0.45 : 0.32;
    const auraGrad = ctx.createRadialGradient(cx, cy + 56, 4, cx, cy + 56, 58);
    auraGrad.addColorStop(0, `rgba(${palette.accentRgb}, ${auraAlpha})`);
    auraGrad.addColorStop(1, `rgba(${palette.accentRgb}, 0)`);
    ctx.fillStyle = auraGrad;
    ctx.beginPath();
    ctx.ellipse(cx, cy + 56, 58, 16, 0, 0, Math.PI * 2);
    ctx.fill();

    // Floating binary particles in IDLE / WORKING
    if (state === "idle" || isWorking) {
      ctx.font = "bold 10px ui-monospace, SFMono-Regular, monospace";
      const particleCount = isWorking ? 5 : 3;
      for (let i = 0; i < particleCount; i++) {
        const phase = (timeSec * (isWorking ? 0.9 : 0.4) + i * 0.31) % 1;
        const px = cx - 64 + ((i * 37) % 128);
        const py = cy + 28 - phase * 92;
        const alpha = Math.sin(phase * Math.PI) * (isWorking ? 0.75 : 0.45);
        ctx.fillStyle = `rgba(${palette.accentRgb}, ${alpha.toFixed(2)})`;
        ctx.fillText(i % 2 === 0 ? "1" : "0", px, py);
      }
    }

    // Tail
    const tailFreq = isDragging ? 12 : isWorking ? 5 : isSleep ? 1.2 : 2.8;
    const tailAmp = isSleep ? 3 : isDragging ? 12 : 9;
    const tailSwing = Math.sin(timeSec * tailFreq) * tailAmp;
    ctx.strokeStyle = palette.headFill;
    ctx.lineWidth = 10;
    ctx.lineCap = "round";
    ctx.beginPath();
    ctx.moveTo(cx + 34, cy + 36);
    if (isSleep) {
      ctx.quadraticCurveTo(cx + 58, cy + 48, cx + 22, cy + 54 + tailSwing * 0.4);
    } else {
      ctx.quadraticCurveTo(
        cx + 68,
        cy + 28 + tailSwing,
        cx + 62,
        cy - 2 + tailSwing,
      );
    }
    ctx.stroke();

    // Dangling paws when DRAGGING
    if (isDragging) {
      const pawSwing = Math.sin(timeSec * 12) * 8;
      ctx.fillStyle = palette.headFill;
      ctx.beginPath();
      ctx.ellipse(cx - 20 + pawSwing, cy + 72, 10, 14, 0.25, 0, Math.PI * 2);
      ctx.ellipse(cx + 20 - pawSwing, cy + 72, 10, 14, -0.25, 0, Math.PI * 2);
      ctx.fill();
    }

    // Dark Hoodie Body
    ctx.fillStyle = palette.hoodieFill;
    ctx.strokeStyle = palette.hoodieStroke;
    ctx.lineWidth = 2;
    ctx.beginPath();
    const bodyHeight = isSleep ? 48 : 58;
    ctx.roundRect(cx - 42, cy + 8, 84, bodyHeight, [26, 26, 20, 20]);
    ctx.fill();
    ctx.stroke();

    // Glowing Circuit Logo on Hoodie
    ctx.strokeStyle = isSleep ? `rgba(${palette.accentRgb}, 0.35)` : palette.accent;
    ctx.lineWidth = 2;
    ctx.shadowColor = palette.accent;
    ctx.shadowBlur = isSleep ? 2 : 8;
    ctx.beginPath();
    ctx.moveTo(cx - 12, cy + 30);
    ctx.lineTo(cx, cy + 22);
    ctx.lineTo(cx + 12, cy + 30);
    ctx.lineTo(cx, cy + 42);
    ctx.closePath();
    ctx.stroke();
    ctx.beginPath();
    ctx.moveTo(cx, cy + 42);
    ctx.lineTo(cx, cy + 50);
    ctx.stroke();
    ctx.shadowBlur = 0;

    // Ear twitch in TALKING mode
    const earTwitch = isTalking ? Math.sin(timeSec * 10) * 3 : 0;

    // Cat Ears
    ctx.fillStyle = palette.headFill;
    ctx.beginPath();
    ctx.moveTo(cx - 38, cy - 24);
    ctx.lineTo(cx - 46 - earTwitch, cy - 64);
    ctx.lineTo(cx - 12, cy - 42);
    ctx.closePath();
    ctx.fill();

    ctx.beginPath();
    ctx.moveTo(cx + 38, cy - 24);
    ctx.lineTo(cx + 46 + earTwitch, cy - 64);
    ctx.lineTo(cx + 12, cy - 42);
    ctx.closePath();
    ctx.fill();

    // Inner Ears
    ctx.fillStyle = palette.earInner;
    ctx.beginPath();
    ctx.moveTo(cx - 34, cy - 28);
    ctx.lineTo(cx - 40 - earTwitch * 0.7, cy - 52);
    ctx.lineTo(cx - 18, cy - 39);
    ctx.closePath();
    ctx.fill();

    ctx.beginPath();
    ctx.moveTo(cx + 34, cy - 28);
    ctx.lineTo(cx + 40 + earTwitch * 0.7, cy - 52);
    ctx.lineTo(cx + 18, cy - 39);
    ctx.closePath();
    ctx.fill();

    // Cat Head
    ctx.fillStyle = palette.headFill;
    ctx.strokeStyle = palette.hoodieStroke;
    ctx.lineWidth = 2;
    ctx.beginPath();
    ctx.ellipse(cx, cy - 16, 44, 38, 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();

    // Headset Band & Earcups
    ctx.strokeStyle = "#334155";
    ctx.lineWidth = 5;
    ctx.beginPath();
    ctx.arc(cx, cy - 16, 46, Math.PI * 1.08, Math.PI * 1.92);
    ctx.stroke();

    ctx.fillStyle = "#1e293b";
    ctx.beginPath();
    ctx.roundRect(cx - 50, cy - 26, 10, 22, 4);
    ctx.roundRect(cx + 40, cy - 26, 10, 22, 4);
    ctx.fill();

    ctx.fillStyle = isSleep ? `rgba(${palette.accentRgb}, 0.3)` : palette.accent;
    ctx.fillRect(cx - 48, cy - 20, 3, 10);
    ctx.fillRect(cx + 45, cy - 20, 3, 10);

    // Holographic sound waves around headset in TALKING mode
    const liveAmp =
      isTalking && amplitude > 0.02
        ? amplitude
        : isTalking
          ? 0.35 + Math.abs(Math.sin(timeSec * 9)) * 0.55
          : 0;

    if (isTalking) {
      for (let w = 0; w < 2; w++) {
        const radius = 14 + w * 9 + liveAmp * 8;
        const alpha = (0.65 - w * 0.25) * (0.4 + liveAmp * 0.6);
        ctx.strokeStyle = `rgba(${palette.accentRgb}, ${alpha.toFixed(2)})`;
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.arc(cx - 52, cy - 15, radius, Math.PI * 0.72, Math.PI * 1.28);
        ctx.stroke();
        ctx.beginPath();
        ctx.arc(cx + 52, cy - 15, radius, -Math.PI * 0.28, Math.PI * 0.28);
        ctx.stroke();
      }
    }

    // Mic boom
    ctx.strokeStyle = "#475569";
    ctx.lineWidth = 2.5;
    ctx.beginPath();
    ctx.moveTo(cx - 44, cy - 8);
    ctx.quadraticCurveTo(cx - 34, cy + 4, cx - 14, cy + 2);
    ctx.stroke();
    ctx.fillStyle = palette.accent;
    ctx.beginPath();
    ctx.arc(cx - 12, cy + 2, isTalking ? 3.5 : 3, 0, Math.PI * 2);
    ctx.fill();

    // Eyes
    const blinkPhase = timeSec % 4.2;
    const isBlinking = !isDragging && !isSleep && blinkPhase > 4.05;

    if (isSleep || isBlinking) {
      ctx.strokeStyle = isSleep ? "#38bdf8" : "#00e5ff";
      ctx.lineWidth = 2.5;
      ctx.beginPath();
      if (isSleep) {
        ctx.arc(cx - 17, cy - 18, 6, 0.15 * Math.PI, 0.85 * Math.PI);
        ctx.stroke();
        ctx.beginPath();
        ctx.arc(cx + 17, cy - 18, 6, 0.15 * Math.PI, 0.85 * Math.PI);
        ctx.stroke();
      } else {
        ctx.moveTo(cx - 24, cy - 18);
        ctx.lineTo(cx - 10, cy - 18);
        ctx.moveTo(cx + 10, cy - 18);
        ctx.lineTo(cx + 24, cy - 18);
        ctx.stroke();
      }
    } else {
      const eyeRadius = isDragging ? 7.5 : isWorking ? 5.5 : 6;
      ctx.fillStyle = "#00e5ff";
      ctx.shadowColor = "#00e5ff";
      ctx.shadowBlur = 10;
      ctx.beginPath();
      ctx.arc(cx - 17, cy - 18, eyeRadius, 0, Math.PI * 2);
      ctx.arc(cx + 17, cy - 18, eyeRadius, 0, Math.PI * 2);
      ctx.fill();
      ctx.shadowBlur = 0;

      // Pupils
      const pupilOffsetY = isWorking ? 1.5 : 0;
      ctx.fillStyle = "#06131a";
      ctx.beginPath();
      ctx.arc(
        cx - 17,
        cy - 18 + pupilOffsetY,
        isDragging ? 2.4 : 3.1,
        0,
        Math.PI * 2,
      );
      ctx.arc(
        cx + 17,
        cy - 18 + pupilOffsetY,
        isDragging ? 2.4 : 3.1,
        0,
        Math.PI * 2,
      );
      ctx.fill();

      // Focused eyebrows in WORKING state
      if (isWorking) {
        ctx.strokeStyle = "#38bdf8";
        ctx.lineWidth = 2;
        ctx.beginPath();
        ctx.moveTo(cx - 25, cy - 27);
        ctx.lineTo(cx - 10, cy - 23);
        ctx.moveTo(cx + 25, cy - 27);
        ctx.lineTo(cx + 10, cy - 23);
        ctx.stroke();
      }
    }

    // Holographic HUD Monocle over right eye
    ctx.strokeStyle = isSleep
      ? "rgba(0, 229, 255, 0.3)"
      : "rgba(0, 229, 255, 0.85)";
    ctx.fillStyle = isSleep
      ? "rgba(0, 229, 255, 0.05)"
      : "rgba(0, 229, 255, 0.14)";
    ctx.lineWidth = 1.8;
    ctx.beginPath();
    ctx.arc(cx + 17, cy - 18, 13, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();

    // Scrolling HUD data lines inside monocle when WORKING
    if (isWorking) {
      ctx.save();
      ctx.beginPath();
      ctx.arc(cx + 17, cy - 18, 11, 0, Math.PI * 2);
      ctx.clip();
      ctx.strokeStyle = "rgba(0, 229, 255, 0.9)";
      ctx.lineWidth = 1.3;
      const scrollY = (timeSec * 24) % 10;
      for (let line = -1; line <= 2; line++) {
        const ly = cy - 26 + line * 6 + scrollY * 0.6;
        ctx.beginPath();
        ctx.moveTo(cx + 8, ly);
        ctx.lineTo(cx + 24, ly);
        ctx.stroke();
      }
      ctx.restore();
    }

    // Nose & Mouth
    ctx.fillStyle = "#f472b6";
    ctx.beginPath();
    ctx.moveTo(cx - 3, cy - 8);
    ctx.lineTo(cx + 3, cy - 8);
    ctx.lineTo(cx, cy - 4);
    ctx.closePath();
    ctx.fill();

    ctx.strokeStyle = "#94a3b8";
    ctx.lineWidth = 1.8;
    if (isDragging) {
      ctx.beginPath();
      ctx.arc(cx, cy + 1, 4, 0, Math.PI * 2);
      ctx.stroke();
    } else if (isTalking) {
      const mouthOpen = 2 + liveAmp * 6.5;
      ctx.fillStyle = "#fb7185";
      ctx.beginPath();
      ctx.ellipse(cx, cy + 1, 5, mouthOpen, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    } else {
      ctx.beginPath();
      ctx.moveTo(cx - 6, cy - 2);
      ctx.quadraticCurveTo(cx - 3, cy + 2, cx, cy - 2);
      ctx.quadraticCurveTo(cx + 3, cy + 2, cx + 6, cy - 2);
      ctx.stroke();
    }

    // Floating Holographic Keyboard (hidden when dragging, dimmed when sleeping)
    if (!isDragging) {
      const kbY = cy + 60;
      const kbAlpha = isSleep ? 0.06 : isWorking ? 0.28 : 0.16;
      const kbStroke = isSleep ? 0.25 : 0.8;
      ctx.fillStyle = `rgba(0, 229, 255, ${kbAlpha})`;
      ctx.strokeStyle = `rgba(0, 229, 255, ${kbStroke})`;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(cx - 46, kbY);
      ctx.lineTo(cx + 46, kbY);
      ctx.lineTo(cx + 56, kbY + 18);
      ctx.lineTo(cx - 56, kbY + 18);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();

      // Mini glowing keys (animated typing highlights when WORKING)
      const activeKey = Math.floor(timeSec * 18) % 14;
      for (let row = 0; row < 2; row++) {
        for (let col = 0; col < 7; col++) {
          const idx = row * 7 + col;
          const isPressed = isWorking && idx === activeKey;
          ctx.fillStyle = isPressed
            ? "#ffffff"
            : isSleep
              ? "rgba(0, 229, 255, 0.2)"
              : "rgba(0, 229, 255, 0.65)";
          const kx = cx - 36 + col * 11;
          const ky = kbY + 4 + row * 7;
          ctx.fillRect(kx, ky, 7, 3.5);
        }
      }

      // Fast typing paws in WORKING state
      if (isWorking) {
        const leftTap = Math.sin(timeSec * 24) * 4;
        const rightTap = Math.cos(timeSec * 24) * 4;
        ctx.fillStyle = "#0f141e";
        ctx.strokeStyle = "#334155";
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.ellipse(cx - 20, kbY + 2 + leftTap, 8, 6, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
        ctx.beginPath();
        ctx.ellipse(cx + 20, kbY + 2 + rightTap, 8, 6, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
    }

    if (petAccessory && petAccessory !== "none") {
      this.renderAccessory(ctx, cx, cy, timeSec, petAccessory, palette);
    }

    ctx.restore();

    // Digital "Zzz..." floating above head in SLEEP state (always unflipped)
    if (isSleep) {
      ctx.save();
      ctx.font = "bold 14px ui-monospace, SFMono-Regular, monospace";
      const zzz = ["Z", "z", "z"];
      zzz.forEach((char, idx) => {
        const phase = (timeSec * 0.45 + idx * 0.28) % 1;
        const zx = cx + 30 + idx * 10 + Math.sin(timeSec * 2 + idx) * 3;
        const zy = cy - 42 - phase * 34;
        const alpha = Math.sin(phase * Math.PI) * 0.9;
        ctx.fillStyle = `rgba(${palette.accentRgb}, ${alpha.toFixed(2)})`;
        ctx.fillText(char, zx, zy);
      });
      ctx.restore();
    }
  }

  private renderRealisticCat(
    ctx: CanvasRenderingContext2D,
    { state, timeSec, facing, amplitude, petAccessory }: RenderParams,
    palette: SkinPalette,
  ): void {
    const r = palette.realistic!;
    const cx = LOGICAL_SIZE / 2;
    const isSleep = state === "sleep";
    const isWorking = state === "working";
    const isTalking = state === "talking";
    const isDragging = state === "dragging";

    const bob = isSleep
      ? Math.sin(timeSec * 1.3) * 1.2
      : isDragging
        ? Math.sin(timeSec * 12) * 2.2
        : isWorking
          ? Math.sin(timeSec * 5.2) * 1.4
          : Math.sin(timeSec * 2.1) * 2.4;

    const cy = (isSleep ? 142 : 128) + bob;

    ctx.save();
    if (facing === "left") {
      ctx.translate(LOGICAL_SIZE, 0);
      ctx.scale(-1, 1);
    }

    // Grounded soft ambient shadow
    const shadowGrad = ctx.createRadialGradient(cx, cy + 68, 6, cx, cy + 68, 62);
    shadowGrad.addColorStop(0, "rgba(0, 0, 0, 0.38)");
    shadowGrad.addColorStop(1, "rgba(0, 0, 0, 0)");
    ctx.fillStyle = shadowGrad;
    ctx.beginPath();
    ctx.ellipse(cx, cy + 68, 62, 14, 0, 0, Math.PI * 2);
    ctx.fill();

    // Plush curved tail with soft tip
    const tailFreq = isDragging ? 11 : isWorking ? 4.2 : isSleep ? 1.0 : 2.3;
    const tailAmp = isSleep ? 2.5 : isDragging ? 10 : 7;
    const tailSwing = Math.sin(timeSec * tailFreq) * tailAmp;
    ctx.lineCap = "round";
    ctx.strokeStyle = r.furShadow;
    ctx.lineWidth = 12;
    ctx.beginPath();
    ctx.moveTo(cx + 34, cy + 40);
    if (isSleep) {
      ctx.quadraticCurveTo(cx + 62, cy + 52, cx + 22, cy + 58 + tailSwing * 0.4);
    } else {
      ctx.quadraticCurveTo(cx + 70, cy + 32 + tailSwing, cx + 62, cy + 2 + tailSwing);
    }
    ctx.stroke();

    ctx.strokeStyle = r.furMain;
    ctx.lineWidth = 9;
    ctx.stroke();

    // Soft light tail tip
    ctx.fillStyle = r.pawTip;
    ctx.beginPath();
    if (isSleep) {
      ctx.arc(cx + 22, cy + 58 + tailSwing * 0.4, 4.5, 0, Math.PI * 2);
    } else {
      ctx.arc(cx + 62, cy + 2 + tailSwing, 4.5, 0, Math.PI * 2);
    }
    ctx.fill();

    // Dangling paws when dragging
    if (isDragging) {
      const pawSwing = Math.sin(timeSec * 12) * 7;
      for (const side of [-1, 1]) {
        const px = cx + side * 20 - side * pawSwing;
        const py = cy + 68;
        ctx.fillStyle = r.furMain;
        ctx.beginPath();
        ctx.ellipse(px, py, 9, 13, side * -0.2, 0, Math.PI * 2);
        ctx.fill();
        ctx.fillStyle = r.pawTip;
        ctx.beginPath();
        ctx.ellipse(px, py + 7, 7, 5, 0, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Soft furry torso with natural vertical shading
    const bodyHeight = isSleep ? 48 : 56;
    const bodyGrad = ctx.createLinearGradient(cx, cy + 6, cx, cy + 8 + bodyHeight);
    bodyGrad.addColorStop(0, r.furMain);
    bodyGrad.addColorStop(1, r.furShadow);
    ctx.fillStyle = bodyGrad;
    ctx.strokeStyle = r.furShadow;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.roundRect(cx - 40, cy + 10, 80, bodyHeight, [28, 28, 22, 22]);
    ctx.fill();
    ctx.stroke();

    // Soft cream/white chest bib
    ctx.fillStyle = r.furLight;
    ctx.beginPath();
    ctx.ellipse(cx, cy + 32, 20, 22, 0, 0, Math.PI * 2);
    ctx.fill();

    // Calico body patches if applicable
    if (r.patchWarm && r.patchDark) {
      ctx.fillStyle = r.patchWarm;
      ctx.beginPath();
      ctx.ellipse(cx - 26, cy + 32, 12, 16, 0.25, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = r.patchDark;
      ctx.beginPath();
      ctx.ellipse(cx + 26, cy + 36, 11, 14, -0.2, 0, Math.PI * 2);
      ctx.fill();
    }

    // Realistic organic curved cat ears with soft inner ear & tufts
    const earTwitch = isTalking ? Math.sin(timeSec * 9) * 2.5 : Math.sin(timeSec * 1.1) > 0.96 ? 2 : 0;
    for (const side of [-1, 1]) {
      const baseOuterX = cx + side * 38;
      const baseOuterY = cy - 22;
      const tipX = cx + side * (42 + earTwitch);
      const tipY = cy - 64;
      const baseInnerX = cx + side * 12;
      const baseInnerY = cy - 44;

      // Outer ear
      ctx.fillStyle =
        side === -1 && r.patchDark
          ? r.patchDark
          : side === 1 && r.patchWarm
            ? r.patchWarm
            : r.furMain;
      ctx.strokeStyle = r.furShadow;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.moveTo(baseOuterX, baseOuterY);
      ctx.quadraticCurveTo(cx + side * 46, cy - 48, tipX, tipY);
      ctx.quadraticCurveTo(cx + side * 24, cy - 58, baseInnerX, baseInnerY);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();

      // Soft pink inner ear
      ctx.fillStyle = palette.earInner;
      ctx.beginPath();
      ctx.moveTo(cx + side * 33, cy - 26);
      ctx.quadraticCurveTo(cx + side * 39, cy - 44, cx + side * (36 + earTwitch * 0.6), cy - 54);
      ctx.quadraticCurveTo(cx + side * 25, cy - 49, cx + side * 18, cy - 40);
      ctx.closePath();
      ctx.fill();

      // Delicate inner ear fur tuft
      ctx.strokeStyle = r.furLight;
      ctx.lineWidth = 1.4;
      ctx.beginPath();
      ctx.moveTo(cx + side * 24, cy - 35);
      ctx.lineTo(cx + side * 30, cy - 39);
      ctx.moveTo(cx + side * 26, cy - 31);
      ctx.lineTo(cx + side * 32, cy - 34);
      ctx.stroke();
    }

    // Cat Head with gentle 3D radial fur lighting
    const headGrad = ctx.createRadialGradient(cx - 10, cy - 28, 6, cx, cy - 16, 48);
    headGrad.addColorStop(0, r.furMain);
    headGrad.addColorStop(0.85, r.furMain);
    headGrad.addColorStop(1, r.furShadow);
    ctx.fillStyle = headGrad;
    ctx.strokeStyle = r.furShadow;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.ellipse(cx, cy - 16, 44, 37, 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();

    // Calico forehead patches
    if (r.patchWarm && r.patchDark) {
      ctx.save();
      ctx.beginPath();
      ctx.ellipse(cx, cy - 16, 43, 36, 0, 0, Math.PI * 2);
      ctx.clip();
      ctx.fillStyle = r.patchDark;
      ctx.beginPath();
      ctx.ellipse(cx - 24, cy - 34, 22, 18, -0.3, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = r.patchWarm;
      ctx.beginPath();
      ctx.ellipse(cx + 26, cy - 32, 20, 17, 0.35, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // Tabby forehead "M" stripes & cheek markings
    if (r.stripeColor) {
      ctx.strokeStyle = r.stripeColor;
      ctx.lineWidth = 2.4;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(cx, cy - 48);
      ctx.lineTo(cx, cy - 38);
      ctx.moveTo(cx - 9, cy - 46);
      ctx.lineTo(cx - 6, cy - 37);
      ctx.moveTo(cx + 9, cy - 46);
      ctx.lineTo(cx + 6, cy - 37);
      // Cheek stripes
      ctx.moveTo(cx - 38, cy - 14);
      ctx.lineTo(cx - 29, cy - 12);
      ctx.moveTo(cx - 36, cy - 8);
      ctx.lineTo(cx - 28, cy - 7);
      ctx.moveTo(cx + 38, cy - 14);
      ctx.lineTo(cx + 29, cy - 12);
      ctx.moveTo(cx + 36, cy - 8);
      ctx.lineTo(cx + 28, cy - 7);
      ctx.stroke();
    }

    // Soft rounded muzzle pads
    ctx.fillStyle = r.furLight;
    ctx.beginPath();
    ctx.ellipse(cx - 7, cy - 4, 11, 8.5, -0.1, 0, Math.PI * 2);
    ctx.ellipse(cx + 7, cy - 4, 11, 8.5, 0.1, 0, Math.PI * 2);
    ctx.fill();

    // Realistic expressive cat eyes
    const blinkPhase = timeSec % 4.4;
    const isBlinking = !isDragging && !isSleep && blinkPhase > 4.24;
    const liveAmp =
      isTalking && amplitude > 0.02
        ? amplitude
        : isTalking
          ? 0.35 + Math.abs(Math.sin(timeSec * 9)) * 0.55
          : 0;

    if (isSleep || isBlinking) {
      ctx.strokeStyle = "#2b2a2f";
      ctx.lineWidth = 2.2;
      ctx.lineCap = "round";
      for (const side of [-1, 1]) {
        ctx.beginPath();
        ctx.arc(cx + side * 16, cy - 19, 6.5, 0.15 * Math.PI, 0.85 * Math.PI);
        ctx.stroke();
      }
    } else {
      const eyeRx = isDragging ? 8 : 7.2;
      const eyeRy = isDragging ? 8.2 : isWorking ? 6.4 : 7.4;
      for (const side of [-1, 1]) {
        const ex = cx + side * 16;
        const ey = cy - 18;
        // Eye outline & iris
        ctx.fillStyle = r.eyeIris;
        ctx.strokeStyle = "#1a1a1f";
        ctx.lineWidth = 1.6;
        ctx.beginPath();
        ctx.ellipse(ex, ey, eyeRx, eyeRy, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();

        // Vertical almond cat pupil (dilates when dragging/excited)
        const pupilW = isDragging ? 4.4 : isWorking ? 2.8 : 2.3;
        const pupilH = isDragging ? 5.6 : 5.2;
        ctx.fillStyle = "#0b0c10";
        ctx.beginPath();
        ctx.ellipse(ex, ey + (isWorking ? 0.8 : 0), pupilW, pupilH, 0, 0, Math.PI * 2);
        ctx.fill();

        // Crisp white specular catchlight
        ctx.fillStyle = "#ffffff";
        ctx.beginPath();
        ctx.arc(ex - 2.2, ey - 2.4, 2.0, 0, Math.PI * 2);
        ctx.fill();
        ctx.beginPath();
        ctx.arc(ex + 2.0, ey + 2.2, 0.9, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // Pink triangle cat nose with subtle highlight
    ctx.fillStyle = r.noseColor;
    ctx.beginPath();
    ctx.moveTo(cx - 4, cy - 9);
    ctx.quadraticCurveTo(cx, cy - 10.5, cx + 4, cy - 9);
    ctx.lineTo(cx, cy - 4.5);
    ctx.closePath();
    ctx.fill();

    // Cat mouth
    ctx.strokeStyle = "#3f3a37";
    ctx.lineWidth = 1.6;
    ctx.lineCap = "round";
    if (isDragging) {
      ctx.fillStyle = "#e07a8a";
      ctx.beginPath();
      ctx.arc(cx, cy + 0.5, 3.6, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    } else if (isTalking) {
      const mouthOpen = 1.8 + liveAmp * 5.2;
      ctx.fillStyle = "#e07a8a";
      ctx.beginPath();
      ctx.ellipse(cx, cy + 0.5, 4.4, mouthOpen, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    } else {
      ctx.beginPath();
      ctx.moveTo(cx, cy - 4.5);
      ctx.lineTo(cx, cy - 2);
      ctx.moveTo(cx - 6, cy - 2);
      ctx.quadraticCurveTo(cx - 3, cy + 1.5, cx, cy - 2);
      ctx.quadraticCurveTo(cx + 3, cy + 1.5, cx + 6, cy - 2);
      ctx.stroke();
    }

    // Delicate cat whiskers (3 per side)
    ctx.strokeStyle = "rgba(255, 255, 255, 0.72)";
    ctx.lineWidth = 1.1;
    for (const side of [-1, 1]) {
      ctx.beginPath();
      ctx.moveTo(cx + side * 20, cy - 7);
      ctx.quadraticCurveTo(cx + side * 36, cy - 10, cx + side * 52, cy - 8);
      ctx.moveTo(cx + side * 21, cy - 4);
      ctx.quadraticCurveTo(cx + side * 37, cy - 4, cx + side * 54, cy - 2);
      ctx.moveTo(cx + side * 20, cy - 1);
      ctx.quadraticCurveTo(cx + side * 35, cy + 2, cx + side * 50, cy + 5);
      ctx.stroke();
    }

    // Realistic Aluminum Laptop in front of the cat (hidden while dragging)
    if (!isDragging) {
      const baseY = cy + 56;
      const lidH = isSleep ? 10 : 34;

      // Subtle screen glow on cat chest when working
      if (isWorking) {
        const glow = ctx.createRadialGradient(cx, baseY - 12, 4, cx, baseY - 12, 46);
        glow.addColorStop(0, "rgba(186, 230, 253, 0.22)");
        glow.addColorStop(1, "rgba(186, 230, 253, 0)");
        ctx.fillStyle = glow;
        ctx.beginPath();
        ctx.arc(cx, baseY - 12, 46, 0, Math.PI * 2);
        ctx.fill();
      }

      // Laptop keyboard deck (trapezoid perspective)
      ctx.fillStyle = r.laptopBase;
      ctx.strokeStyle = r.laptopLidEdge;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.moveTo(cx - 46, baseY);
      ctx.lineTo(cx + 46, baseY);
      ctx.lineTo(cx + 54, baseY + 14);
      ctx.lineTo(cx - 54, baseY + 14);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();

      // Dark recessed key rows & trackpad
      ctx.fillStyle = "#181a1f";
      ctx.fillRect(cx - 38, baseY + 2.5, 76, 6.5);
      ctx.fillStyle = "rgba(255, 255, 255, 0.14)";
      for (let col = 0; col < 10; col++) {
        ctx.fillRect(cx - 36 + col * 7.4, baseY + 3.5, 5.6, 2);
        ctx.fillRect(cx - 36 + col * 7.4, baseY + 6.3, 5.6, 2);
      }
      ctx.fillStyle = "rgba(255, 255, 255, 0.1)";
      ctx.fillRect(cx - 12, baseY + 10.2, 24, 2.5);

      // Laptop lid / screen back facing viewer slightly tilted
      const lidGrad = ctx.createLinearGradient(cx - 44, baseY - lidH, cx + 44, baseY);
      lidGrad.addColorStop(0, r.laptopLidEdge);
      lidGrad.addColorStop(0.5, r.laptopLid);
      lidGrad.addColorStop(1, r.laptopBase);
      ctx.fillStyle = lidGrad;
      ctx.strokeStyle = r.laptopLidEdge;
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.roundRect(cx - 44, baseY - lidH, 88, lidH, [5, 5, 1, 1]);
      ctx.fill();
      ctx.stroke();

      if (!isSleep) {
        // Screen inner bezel with live code lines
        ctx.fillStyle = r.laptopScreenBg;
        ctx.beginPath();
        ctx.roundRect(cx - 40, baseY - lidH + 3, 80, lidH - 6, 3);
        ctx.fill();

        const scroll = isWorking ? (timeSec * 14) % 8 : 0;
        const lineColors = ["#60a5fa", "#4cc38a", "#e5a93c", "#a1a1a6"];
        for (let i = 0; i < 4; i++) {
          const ly = baseY - lidH + 8 + i * 5.5 - (isWorking ? scroll * 0.25 : 0);
          if (ly < baseY - lidH + 5 || ly > baseY - 5) continue;
          ctx.fillStyle = lineColors[i % lineColors.length]!;
          const lw = 22 + ((i * 19 + 13) % 34);
          ctx.fillRect(cx - 35 + (i % 2) * 6, ly, lw, 2);
        }
      }

      // Cute realistic paws resting / typing beside the laptop
      const leftTap = isWorking ? Math.sin(timeSec * 22) * 2.5 : 0;
      const rightTap = isWorking ? Math.cos(timeSec * 22) * 2.5 : 0;
      for (const [side, tap] of [
        [-1, leftTap],
        [1, rightTap],
      ] as const) {
        const px = cx + side * 24;
        const py = baseY + 3 + tap;
        ctx.fillStyle = r.pawTip;
        ctx.strokeStyle = r.furShadow;
        ctx.lineWidth = 1.2;
        ctx.beginPath();
        ctx.ellipse(px, py, 8.5, 5.5, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();
      }
    }

    if (petAccessory && petAccessory !== "none") {
      this.renderAccessory(ctx, cx, cy, timeSec, petAccessory, palette);
    }

    ctx.restore();

    // Soft floating "Zzz" in sleep state
    if (isSleep) {
      ctx.save();
      ctx.font = "500 13px ui-monospace, SFMono-Regular, monospace";
      const zzz = ["Z", "z", "z"];
      zzz.forEach((char, idx) => {
        const phase = (timeSec * 0.45 + idx * 0.28) % 1;
        const zx = cx + 30 + idx * 10 + Math.sin(timeSec * 2 + idx) * 3;
        const zy = cy - 42 - phase * 32;
        const alpha = Math.sin(phase * Math.PI) * 0.85;
        ctx.fillStyle = `rgba(237, 237, 237, ${alpha.toFixed(2)})`;
        ctx.fillText(char, zx, zy);
      });
      ctx.restore();
    }
  }

  private renderAccessory(
    ctx: CanvasRenderingContext2D,
    cx: number,
    cy: number,
    timeSec: number,
    accessory: string,
    palette: SkinPalette,
  ): void {
    ctx.save();
    if (accessory === "glasses") {
      // Cyber Visor Sunglasses across eyes
      ctx.fillStyle = `rgba(${palette.accentRgb}, 0.28)`;
      ctx.strokeStyle = palette.accent;
      ctx.lineWidth = 2;
      ctx.shadowColor = palette.accent;
      ctx.shadowBlur = 8;
      ctx.beginPath();
      ctx.roundRect(cx - 32, cy - 26, 26, 15, 4);
      ctx.roundRect(cx + 6, cy - 26, 26, 15, 4);
      ctx.fill();
      ctx.stroke();
      ctx.beginPath();
      ctx.moveTo(cx - 6, cy - 19);
      ctx.lineTo(cx + 6, cy - 19);
      ctx.stroke();
    } else if (accessory === "crown") {
      // Golden Dev Crown floating gently atop head
      const floatY = Math.sin(timeSec * 3) * 1.8;
      const topY = cy - 60 + floatY;
      ctx.fillStyle = "#fbbf24";
      ctx.strokeStyle = "#fef08a";
      ctx.lineWidth = 1.5;
      ctx.shadowColor = "#fbbf24";
      ctx.shadowBlur = 8;
      ctx.beginPath();
      ctx.moveTo(cx - 18, topY + 14);
      ctx.lineTo(cx - 21, topY + 2);
      ctx.lineTo(cx - 9, topY + 8);
      ctx.lineTo(cx, topY - 4);
      ctx.lineTo(cx + 9, topY + 8);
      ctx.lineTo(cx + 21, topY + 2);
      ctx.lineTo(cx + 18, topY + 14);
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    } else if (accessory === "headphones") {
      // Chunky Glowing Lo-Fi Studio Headphones
      ctx.strokeStyle = palette.accent;
      ctx.lineWidth = 4;
      ctx.shadowColor = palette.accent;
      ctx.shadowBlur = 10;
      ctx.beginPath();
      ctx.arc(cx, cy - 16, 49, Math.PI * 1.05, Math.PI * 1.95);
      ctx.stroke();
      ctx.fillStyle = "#0f172a";
      ctx.beginPath();
      ctx.roundRect(cx - 55, cy - 30, 14, 28, 6);
      ctx.roundRect(cx + 41, cy - 30, 14, 28, 6);
      ctx.fill();
      ctx.stroke();
    } else if (accessory === "halo") {
      // Floating Neon Code Halo
      const floatY = Math.sin(timeSec * 3.2) * 2.5;
      ctx.strokeStyle = palette.accent;
      ctx.lineWidth = 3;
      ctx.shadowColor = palette.accent;
      ctx.shadowBlur = 12;
      ctx.beginPath();
      ctx.ellipse(cx, cy - 66 + floatY, 24, 6, 0, 0, Math.PI * 2);
      ctx.stroke();
    }
    ctx.restore();
  }
}
