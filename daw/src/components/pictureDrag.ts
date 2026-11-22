import type { PictureFrame } from "../pictureFrame";

/** A point in the view box units of a picture's SVG, from a pointer event. */
export function pointInPicture(event: { clientX: number; clientY: number }, svg: SVGSVGElement, frame: PictureFrame): { x: number; y: number } {
  const rect = svg.getBoundingClientRect();
  const width = rect.width || frame.width;
  const height = rect.height || frame.height;
  return { x: ((event.clientX - rect.left) / width) * frame.width, y: ((event.clientY - rect.top) / height) * frame.height };
}

/**
 * Pointer handlers for a drag in a picture. On press, `grab` gets the point
 * and returns what the drag moves, or null to ignore the press. Each move
 * then calls `move` with the distance from the press, in view box units, so
 * the values follow the pointer from where they started.
 */
export function pictureDrag<Grab>(frame: PictureFrame, grab: (x: number, y: number) => Grab | null, move: (grabbed: Grab, dx: number, dy: number, event: PointerEvent) => void) {
  let held: { grabbed: Grab; x: number; y: number; pointer: number } | null = null;
  return {
    onPointerDown(event: PointerEvent & { currentTarget: SVGSVGElement }) {
      if (event.button !== 0) return;
      const at = pointInPicture(event, event.currentTarget, frame);
      const grabbed = grab(at.x, at.y);
      if (grabbed == null) return;
      event.preventDefault();
      event.currentTarget.setPointerCapture?.(event.pointerId);
      held = { grabbed, x: at.x, y: at.y, pointer: event.pointerId };
    },
    onPointerMove(event: PointerEvent & { currentTarget: SVGSVGElement }) {
      if (!held || event.pointerId !== held.pointer) return;
      const at = pointInPicture(event, event.currentTarget, frame);
      move(held.grabbed, at.x - held.x, at.y - held.y, event);
    },
    onPointerUp(event: PointerEvent & { currentTarget: SVGSVGElement }) {
      if (held && event.pointerId === held.pointer) held = null;
    },
  };
}
