import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface PetPhysicsOptions {
  canvas: HTMLCanvasElement;
  ctx: CanvasRenderingContext2D;
  onDragChange: (dragging: boolean) => void;
}

const HIT_RADIUS_CSS = 8;
const DRAG_THRESHOLD_PX = 4;

/**
 * Checks whether the given CSS coordinates hit (or are within a small tolerance of)
 * a non-transparent pixel on the canvas.
 */
export function isOpaquePixel(
  canvas: HTMLCanvasElement,
  ctx: CanvasRenderingContext2D,
  clientX: number,
  clientY: number,
): boolean {
  const rect = canvas.getBoundingClientRect();
  if (rect.width === 0 || rect.height === 0) {
    return false;
  }

  const scaleX = canvas.width / rect.width;
  const scaleY = canvas.height / rect.height;
  const cx = Math.floor((clientX - rect.left) * scaleX);
  const cy = Math.floor((clientY - rect.top) * scaleY);

  if (cx < 0 || cy < 0 || cx >= canvas.width || cy >= canvas.height) {
    return false;
  }

  const rx = Math.max(1, Math.round(HIT_RADIUS_CSS * scaleX));
  const ry = Math.max(1, Math.round(HIT_RADIUS_CSS * scaleY));
  const x0 = Math.max(0, cx - rx);
  const y0 = Math.max(0, cy - ry);
  const w = Math.min(canvas.width - x0, cx + rx - x0 + 1);
  const h = Math.min(canvas.height - y0, cy + ry - y0 + 1);

  const data = ctx.getImageData(x0, y0, w, h).data;
  for (let i = 3; i < data.length; i += 4) {
    if ((data[i] ?? 0) > 15) {
      return true;
    }
  }
  return false;
}

export function attachPetPhysics({
  canvas,
  ctx,
  onDragChange,
}: PetPhysicsOptions): () => void {
  const appWindow = getCurrentWindow();
  let isDragging = false;
  let pendingDrag: { startX: number; startY: number } | null = null;

  const endDrag = async () => {
    pendingDrag = null;
    if (!isDragging) return;
    isDragging = false;
    canvas.classList.remove("dragging");
    onDragChange(false);

    try {
      await invoke("set_dragging", { dragging: false });
      await invoke("clamp_window_to_screen");
    } catch (err) {
      console.error("Gagal menyelesaikan drag:", err);
    }
  };

  const handlePointerDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    if (!isOpaquePixel(canvas, ctx, event.clientX, event.clientY)) return;

    pendingDrag = { startX: event.clientX, startY: event.clientY };
  };

  const handlePointerMove = (event: PointerEvent) => {
    if (!pendingDrag || isDragging) return;
    if ((event.buttons & 1) === 0) {
      pendingDrag = null;
      return;
    }

    const dx = event.clientX - pendingDrag.startX;
    const dy = event.clientY - pendingDrag.startY;
    if (Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;

    pendingDrag = null;
    isDragging = true;
    canvas.classList.add("dragging");
    onDragChange(true);

    // Fire-and-forget state update so OS native startDragging() runs immediately on the active gesture
    void invoke("set_dragging", { dragging: true }).catch((err) => {
      console.error("Gagal mengubah status drag:", err);
    });

    void appWindow
      .startDragging()
      .catch((err) => {
        console.error("Gagal memulai drag jendela:", err);
      })
      .finally(() => {
        void endDrag();
      });
  };

  const handlePointerUp = () => {
    pendingDrag = null;
    void endDrag();
  };

  const handleWindowBlur = () => {
    pendingDrag = null;
    void endDrag();
  };

  canvas.addEventListener("pointerdown", handlePointerDown);
  window.addEventListener("pointermove", handlePointerMove);
  window.addEventListener("pointerup", handlePointerUp);
  window.addEventListener("blur", handleWindowBlur);

  return () => {
    canvas.removeEventListener("pointerdown", handlePointerDown);
    window.removeEventListener("pointermove", handlePointerMove);
    window.removeEventListener("pointerup", handlePointerUp);
    window.removeEventListener("blur", handleWindowBlur);
  };
}
