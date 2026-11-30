import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface PetPhysicsOptions {
  canvas: HTMLCanvasElement;
  ctx: CanvasRenderingContext2D;
  onDragChange: (dragging: boolean) => void;
}

/**
 * Checks whether the given CSS coordinates hit a non-transparent pixel on the canvas.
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

  const dpr = window.devicePixelRatio || 1;
  const x = Math.floor((clientX - rect.left) * dpr);
  const y = Math.floor((clientY - rect.top) * dpr);

  if (x < 0 || y < 0 || x >= canvas.width || y >= canvas.height) {
    return false;
  }

  const pixel = ctx.getImageData(x, y, 1, 1).data;
  const alpha = pixel[3] ?? 0;
  return alpha > 20;
}

export function attachPetPhysics({
  canvas,
  ctx,
  onDragChange,
}: PetPhysicsOptions): () => void {
  const appWindow = getCurrentWindow();
  let isDragging = false;

  const endDrag = async () => {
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

  const handlePointerDown = async (event: PointerEvent) => {
    if (event.button !== 0) return;
    if (!isOpaquePixel(canvas, ctx, event.clientX, event.clientY)) return;

    event.preventDefault();
    isDragging = true;
    canvas.classList.add("dragging");
    onDragChange(true);

    try {
      await invoke("set_dragging", { dragging: true });
      await appWindow.startDragging();
    } catch (err) {
      console.error("Gagal memulai drag jendela:", err);
    } finally {
      await endDrag();
    }
  };

  const handlePointerUp = () => {
    void endDrag();
  };

  const handleWindowBlur = () => {
    void endDrag();
  };

  canvas.addEventListener("pointerdown", handlePointerDown);
  window.addEventListener("pointerup", handlePointerUp);
  window.addEventListener("blur", handleWindowBlur);

  return () => {
    canvas.removeEventListener("pointerdown", handlePointerDown);
    window.removeEventListener("pointerup", handlePointerUp);
    window.removeEventListener("blur", handleWindowBlur);
  };
}
