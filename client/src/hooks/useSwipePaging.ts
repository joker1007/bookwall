import { useEffect, useRef, useState } from "react";
import type { RefObject } from "react";

const MIN_DISTANCE_PX = 50;
const MAX_DURATION_MS = 800;
// Horizontal travel must dominate vertical so a vertical scroll never pages.
const HORIZONTAL_RATIO = 1.5;

export const SWIPE_IGNORE_ATTR = "data-reader-swipe-ignore";

interface SwipePagingOptions {
  // Finger moved right-to-left / left-to-right.
  onSwipeLeft: () => void;
  onSwipeRight: () => void;
  paused?: boolean;
  // Touches starting inside this element are left alone (it pages on its own).
  excludeRef?: RefObject<HTMLElement | null>;
}

interface Gesture {
  x: number;
  y: number;
  time: number;
  scrollers: [HTMLElement, number][];
}

function horizontalScrollers(
  from: EventTarget | null,
  root: HTMLElement,
): [HTMLElement, number][] {
  const result: [HTMLElement, number][] = [];
  let el = from instanceof HTMLElement ? from : null;
  while (el && el !== root) {
    if (el.scrollWidth > el.clientWidth) result.push([el, el.scrollLeft]);
    el = el.parentElement;
  }
  return result;
}

export function useSwipePaging({
  onSwipeLeft,
  onSwipeRight,
  paused = false,
  excludeRef,
}: SwipePagingOptions) {
  const [root, setRoot] = useState<HTMLElement | null>(null);
  const handlers = useRef({ onSwipeLeft, onSwipeRight });
  const gesture = useRef<Gesture | null>(null);
  useEffect(() => {
    handlers.current = { onSwipeLeft, onSwipeRight };
  }, [onSwipeLeft, onSwipeRight]);

  useEffect(() => {
    if (!root || paused) return;
    const onStart = (e: TouchEvent) => {
      const target = e.target as Element | null;
      if (
        e.touches.length !== 1 ||
        target?.closest(`[${SWIPE_IGNORE_ATTR}]`) ||
        (target && excludeRef?.current?.contains(target))
      ) {
        gesture.current = null;
        return;
      }
      const t = e.touches[0];
      gesture.current = {
        x: t.clientX,
        y: t.clientY,
        time: e.timeStamp,
        scrollers: horizontalScrollers(e.target, root),
      };
    };

    const onMove = (e: TouchEvent) => {
      if (e.touches.length > 1) gesture.current = null;
    };

    const onEnd = (e: TouchEvent) => {
      const g = gesture.current;
      gesture.current = null;
      if (!g || e.touches.length > 0) return;
      // Pinch-zoomed in: a horizontal drag pans the zoomed view.
      if ((window.visualViewport?.scale ?? 1) > 1.01) return;
      // A wide page that scrolled consumed the drag; at its edge it pages.
      if (g.scrollers.some(([el, left]) => el.scrollLeft !== left)) return;
      const t = e.changedTouches[0];
      const dx = t.clientX - g.x;
      const dy = t.clientY - g.y;
      if (e.timeStamp - g.time > MAX_DURATION_MS) return;
      if (Math.abs(dx) < MIN_DISTANCE_PX) return;
      if (Math.abs(dx) < Math.abs(dy) * HORIZONTAL_RATIO) return;
      if (dx < 0) handlers.current.onSwipeLeft();
      else handlers.current.onSwipeRight();
    };

    const onCancel = () => {
      gesture.current = null;
    };

    root.addEventListener("touchstart", onStart, { passive: true });
    root.addEventListener("touchmove", onMove, { passive: true });
    root.addEventListener("touchend", onEnd);
    root.addEventListener("touchcancel", onCancel);
    return () => {
      root.removeEventListener("touchstart", onStart);
      root.removeEventListener("touchmove", onMove);
      root.removeEventListener("touchend", onEnd);
      root.removeEventListener("touchcancel", onCancel);
    };
  }, [root, paused, excludeRef]);

  return setRoot;
}
