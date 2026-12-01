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
    { state, timeSec, facing, amplitude, petSkin, petAccessory }: RenderParams,
  ): void {
    const palette = getSkinPalette(petSkin);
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
