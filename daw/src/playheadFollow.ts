/** How a timeline scrolls along with the playhead while a song plays, and
 *  how it lets go when the person scrolls away.
 *
 *  The view follows while the playhead is in it: it turns the page when the
 *  playhead nears the right edge, and it follows a jump, such as a loop
 *  starting over. A scroll by the person stops the following, so the view
 *  stays where they put it. The view follows again when the playhead comes
 *  into it by itself, or when playback starts again. */
export interface PlayheadFollow {
  /** The scroll position for the playhead at `x`, or null to leave it. */
  step(view: FollowView, x: number): number | null;
  /** Where the view landed after the scroll `step` asked for. The browser
   *  may stop it short at the end of the content. */
  landed(scrollLeft: number): void;
  /** The view moved, by the person or by code. A move to anywhere but where
   *  the last follow landed came from the person. */
  scrolled(scrollLeft: number): void;
  /** Playback started: follow again from here. */
  restart(): void;
}

export interface FollowView {
  /** The scroll position and visible width, in content pixels. */
  scrollLeft: number;
  width: number;
  /** Pixels at the view's left edge that a fixed column covers. */
  covered: number;
}

/** The distance from the edge at which the page turns. */
const MARGIN_PX = 48;

export function createPlayheadFollow(): PlayheadFollow {
  let following = true;
  let fresh = true;
  let asked: number | null = null;
  let lastX: number | null = null;

  return {
    step(view, x) {
      const left = view.scrollLeft + view.covered;
      const right = view.scrollLeft + view.width;
      const visible = x >= left && x <= right;
      const jumpedBack = lastX != null && x < lastX - 1;
      lastX = x;
      if (visible) following = true;
      let target: number | null = null;
      if (fresh && !visible) target = x - view.covered - MARGIN_PX;
      else if (visible && x > right - MARGIN_PX) target = x - view.covered - MARGIN_PX;
      else if (!visible && following && (x > right || jumpedBack)) target = x - view.covered - MARGIN_PX;
      fresh = false;
      if (target == null) return null;
      asked = Math.max(0, target);
      return asked;
    },
    landed(scrollLeft) {
      asked = scrollLeft;
    },
    scrolled(scrollLeft) {
      if (asked != null && Math.abs(scrollLeft - asked) <= 1) return;
      asked = null;
      following = false;
    },
    restart() {
      following = true;
      fresh = true;
      asked = null;
      lastX = null;
    },
  };
}
