// What fingers do: swipe a row, hold it, turn a page, and pull one down.
//
// Rows let the browser scroll up and down (`touch-action: pan-y`), so only
// sideways drags come here. Emails' frames keep their touches to themselves:
// Safari runs no listeners in them.
import { el, icon, still } from "./common.js";

/** From the edges, iPhones go back and forward. */
const EDGE = 24;
/** How far a finger moves before it's dragging rather than tapping. */
const SLOP = 10;
/** How far a row goes for its first action. The second's is over half its width. */
const NEAR = 64;
const HOLD_MS = 420;

let busy = 0;
const waiting = new Set();

/** Whether a finger or an animation has hold of the lists; if so, `then` runs after. */
export function touching(then) {
  if (busy) waiting.add(then);
  return busy > 0;
}

function settle() {
  busy--;
  if (busy) return;
  for (const then of [...waiting]) {
    waiting.delete(then);
    then();
  }
}

/** Runs `animate` with the lists left as they are meanwhile. */
export async function during(animate) {
  busy++;
  try {
    return await animate();
  } finally {
    settle();
  }
}

const moves = (box, by, ms) => {
  if (still()) return Promise.resolve();
  const to = { transform: `translateX(${by}px)` };
  return box.animate([to], { duration: ms, easing: "ease-out", fill: "forwards" }).finished;
};

/** Takes a row out of its list: off to a side, if it was swiped there, and then its room. */
export const leave = (slot, side = 0) =>
  during(async () => {
    const row = slot.querySelector(".mail");
    if (side) await moves(row, side * slot.offsetWidth, 160);
    if (!still()) {
      const height = `${slot.offsetHeight}px`;
      const shrinks = [{ height, opacity: side ? 1 : 0.6 }, { height: "0px", opacity: side ? 1 : 0 }];
      await slot.animate(shrinks, { duration: 170, easing: "ease-in-out" }).finished;
    }
    slot.hidden = true;
  });

/** Lets a swiped row back to its place. */
async function back(slot) {
  const row = slot.querySelector(".mail");
  await moves(row, 0, 180);
  row.style.transform = "";
  for (const running of row.getAnimations()) running.cancel();
  slot.classList.remove("swiped");
  slot.querySelector(".under")?.remove();
}

/**
 * Makes the rows in `box` (`.slot`s with a `.mail`) follow fingers.
 * `offers(slot, side)` has the two actions for a swipe to a side (1 is
 * right), as { icon, label, color }; `act(slot, action, side)` does one, and
 * resolves to whether the row left. `touched` hears of a finger on a row,
 * and `held`, if there is one, of one that stayed.
 */
export function rowGestures(box, { offers, act, touched, held }) {
  let drag;
  let heldAt = 0;

  const drop = () => {
    clearTimeout(drag?.hold);
    drag = undefined;
  };

  box.addEventListener(
    "touchstart",
    (e) => {
      const slot = e.target.closest(".slot");
      if (drag?.on) return;
      drop();
      if (!slot || e.touches.length > 1 || slot.classList.contains("swiped")) return;
      const { clientX: x, clientY: y } = e.touches[0];
      drag = { slot, x, y, fixed: x < EDGE || x > innerWidth - EDGE };
      const hold = () => {
        drop();
        heldAt = Date.now();
        navigator.vibrate?.(12);
        held(slot);
      };
      if (held) drag.hold = setTimeout(hold, HOLD_MS);
      touched?.(slot);
    },
    { passive: true },
  );

  box.addEventListener(
    "touchmove",
    (e) => {
      if (!drag) return;
      const { clientX, clientY } = e.touches[0];
      const [by, down] = [clientX - drag.x, clientY - drag.y];
      if (!drag.on) {
        if (Math.abs(down) > SLOP) return drop();
        if (Math.abs(by) < SLOP || Math.abs(by) < Math.abs(down)) return;
        clearTimeout(drag.hold);
        if (drag.fixed || !offers) return drop();
        drag.on = true;
        drag.start = by;
        busy++;
        drag.slot.classList.add("swiped");
        drag.under = el("div", "under");
        drag.slot.prepend(drag.under);
      }
      follow(drag, by - drag.start, offers);
      drag.last = { by, at: e.timeStamp, before: drag.last };
      if (drag.last.before) drag.last.before.before = undefined;
    },
    { passive: true },
  );

  const end = async (cancelled) => {
    const { slot, on, action, side, last } = drag ?? {};
    const first = drag?.first;
    drop();
    if (!on) return;
    // A quick flick counts for a short swipe.
    const before = last?.before;
    const speed = before ? ((last.by - before.by) * side) / Math.max(1, last.at - before.at) : 0;
    const chosen = cancelled ? undefined : (action ?? (speed > 0.9 ? first : undefined));
    try {
      if (!chosen || !(await act(slot, chosen, side))) await back(slot);
    } finally {
      settle();
    }
  };
  box.addEventListener("touchend", () => end(false));
  box.addEventListener("touchcancel", () => end(true));

  // Lifting the finger after holding a row isn't a tap on it.
  box.addEventListener(
    "click",
    (e) => {
      if (Date.now() - heldAt > 700) return;
      heldAt = 0;
      e.preventDefault();
      e.stopPropagation();
    },
    true,
  );
  box.addEventListener("contextmenu", (e) => {
    if (matchMedia("(pointer: coarse)").matches && e.target.closest(".slot")) e.preventDefault();
  });
}

/** Moves a dragged row `by`, and shows what letting go would do. */
function follow(drag, by, offers) {
  const side = Math.sign(by) || 1;
  if (side !== drag.side) {
    drag.side = side;
    [drag.first, drag.second] = offers(drag.slot, side);
    drag.shown = undefined;
  }
  const far = Math.abs(by);
  const { first, second, slot, under } = drag;
  const near = first ?? second;
  // Without an action, it gives a little.
  const width = near ? far : far / 5;
  slot.querySelector(".mail").style.transform = `translateX(${side * width}px)`;
  const wide = Math.max(180, slot.offsetWidth * 0.5);
  drag.action = far > wide && second ? second : far > NEAR ? first : undefined;
  const shown = drag.action ?? near;
  if (!shown) return;
  if (shown !== drag.shown) {
    under.replaceChildren(icon(shown.icon), shown.label);
    under.className = `under ${side > 0 ? "right" : "left"} ${shown.name}`;
    if (drag.shown) navigator.vibrate?.(8);
    drag.shown = shown;
  }
  under.classList.toggle("ready", !!drag.action);
}

/**
 * Lets a finger turn `box` like a page: swiped left, `turn(1)` puts the next
 * one in it, and swiped right, `turn(-1)` the one before.
 */
export function pageGestures(box, turn) {
  let drag;

  box.addEventListener(
    "touchstart",
    (e) => {
      if (drag?.on) return;
      const { clientX: x, clientY: y } = e.touches[0];
      drag = e.touches.length > 1 || x < EDGE || x > innerWidth - EDGE ? undefined : { x, y };
    },
    { passive: true },
  );
  box.addEventListener(
    "touchmove",
    (e) => {
      if (!drag) return;
      const { clientX, clientY } = e.touches[0];
      const [by, down] = [clientX - drag.x, clientY - drag.y];
      if (!drag.on) {
        if (Math.abs(down) > SLOP) drag = undefined;
        if (!drag || Math.abs(by) < SLOP || Math.abs(by) < Math.abs(down)) return;
        drag.on = true;
        drag.start = by;
        busy++;
      }
      drag.speed = (by - (drag.by ?? by)) / Math.max(1, e.timeStamp - (drag.at ?? 0));
      Object.assign(drag, { by, at: e.timeStamp });
      box.style.transform = `translateX(${by - drag.start}px)`;
    },
    { passive: true },
  );

  const end = async (cancelled) => {
    const { on, by, start, speed } = drag ?? {};
    if (!on) return (drag = undefined);
    const side = Math.sign(by - start);
    const turns = !cancelled && (Math.abs(by - start) > box.offsetWidth * 0.28 || speed * side > 0.4);
    try {
      if (turns) {
        await moves(box, side * box.offsetWidth, 130);
        turn(-side);
        box.style.transform = `translateX(${-side * box.offsetWidth}px)`;
        for (const running of box.getAnimations()) running.cancel();
      }
      await moves(box, 0, 170);
    } finally {
      box.style.transform = "";
      for (const running of box.getAnimations()) running.cancel();
      drag = undefined;
      settle();
    }
  };
  box.addEventListener("touchend", () => end(false));
  box.addEventListener("touchcancel", () => end(true));
}

/** Runs `refresh` when the page is pulled down from its top, with `spinner` to show it. */
export function pullToRefresh(spinner, allowed, refresh) {
  const READY = 58;
  let from;
  let pulled = 0;
  let running = false;

  const show = (height, turn) => {
    spinner.style.height = `${height}px`;
    spinner.firstElementChild.style.transform = `rotate(${turn}deg)`;
    spinner.firstElementChild.style.opacity = Math.min(1, height / READY);
  };
  addEventListener(
    "touchstart",
    ({ touches }) => {
      from = undefined;
      if (running || touches.length > 1 || scrollY > 0 || !allowed()) return;
      from = { x: touches[0].clientX, y: touches[0].clientY };
      spinner.classList.remove("eases");
    },
    { passive: true },
  );
  addEventListener(
    "touchmove",
    ({ touches }) => {
      if (!from) return;
      const down = touches[0].clientY - from.y;
      if (!pulled && (Math.abs(touches[0].clientX - from.x) > Math.abs(down) || down < 0 || scrollY > 0)) {
        if (Math.hypot(down, touches[0].clientX - from.x) > SLOP) from = undefined;
        return;
      }
      if (down < SLOP && !pulled) return;
      pulled = Math.max(0, Math.min(96, (down - SLOP) * 0.45));
      show(pulled, pulled * 3);
    },
    { passive: true },
  );
  const end = async () => {
    if (!from) return;
    from = undefined;
    const enough = pulled >= READY;
    pulled = 0;
    spinner.classList.add("eases");
    if (enough) {
      running = true;
      show(READY, 0);
      spinner.classList.add("turns");
      await refresh();
      spinner.classList.remove("turns");
      running = false;
    }
    show(0, 0);
  };
  addEventListener("touchend", end);
  addEventListener("touchcancel", end);
}
