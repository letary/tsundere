// The touch events of an app as the LeCodes SDK delivers them: the host calls a function per event
// (`setEvents`) with a node and numbers; the SDK finds who listens, makes the event and calls the
// app's handlers. What it measures is everything around a handler's few numbers: an event made per call,
// a `Map` of listeners by id, arrays of handlers called one by one, handlers kept in object
// literals and closures, chained subscriptions. Four kinds of screen:
//
//   cards    many buttons, each subscribed when the screen is built (`.onTouchStart().onClick()`)
//   drag     a gesture that tracks its finger: the speed of every move from the events' times
//   pinch    two fingers of one gesture, their moves interleaved
//   board    a 2D scene: its event extends the button's (the world's point, the time inherited),
//            and its listeners come and go between the gestures
//
// The events are generic as the SDK's are: a handler's event names the type of its target
// (`TouchStartEvent<Button>`), which changes nothing of the event's layout. The parameters of the
// app's handlers are annotated here as a bundler types them from the signatures they are written
// for; an app leaves them out.
//
// Up to 8eb60e3 the host called one emitter for every event, `emit(id, kind, ...)` with a `switch`
// on the kind, as the SDK did: what docs/ and comments measured of `emit` is of that version.

class TouchStartEvent<T = any, H extends TrackHandler = TrackHandler> {
  readonly type = "touchstart";
  readonly pointerId: i32 = 0;
  readonly clientX: f64 = 0;
  readonly clientY: f64 = 0;
  readonly time: f64 = 0;
  target!: T;
  _trackHandler?: H;
  constructor(clientX: f64, clientY: f64, pointerId: i32, time: f64) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.pointerId = pointerId;
    this.time = time;
  }
  track(handler: H): void {
    this._trackHandler = handler;
  }
}

class TouchStartEvent2D<T = any> extends TouchStartEvent<T> {
  worldX: f64 = 0;
  worldY: f64 = 0;
}

class ClickEvent<T = any> {
  readonly type = "click";
  readonly pointerId: i32 = 0;
  readonly clientX: f64 = 0;
  readonly clientY: f64 = 0;
  readonly time: f64 = 0;
  target!: T;
  constructor(clientX: f64, clientY: f64, pointerId: i32, time: f64) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.pointerId = pointerId;
    this.time = time;
  }
}

class TouchMoveEvent {
  readonly clientX: f64 = 0;
  readonly clientY: f64 = 0;
  readonly deltaX: f64 = 0;
  readonly deltaY: f64 = 0;
  readonly time: f64 = 0;
  constructor(clientX: f64, clientY: f64, deltaX: f64, deltaY: f64, time: f64) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.deltaX = deltaX;
    this.deltaY = deltaY;
    this.time = time;
  }
}

interface TrackHandler {
  onMove?(pos: TouchMoveEvent): void;
  onEnd?(pos: TouchMoveEvent): void;
}

// ---- the SDK ----------------------------------------------------------------------------------

class Button {
  id = 0;
  readonly clickListeners: ((ev: ClickEvent<Button>) => void)[] = [];
  readonly touchStartListeners: ((ev: TouchStartEvent<Button>) => void)[] = [];
  onClick(callback: (ev: ClickEvent<Button>) => void): this {
    this.clickListeners.push(callback);
    return this;
  }
  onTouchStart(callback: (ev: TouchStartEvent<Button>) => void): this {
    this.touchStartListeners.push(callback);
    return this;
  }
  _emitClick(pointerId: number, x: number, y: number, time: number): void {
    const ev = new ClickEvent<Button>(x, y, pointerId, time);
    ev.target = this;
    for (const callback of this.clickListeners) callback(ev);
  }
  _emitTouchStart(pointerId: number, x: number, y: number, time: number): TrackHandler | null {
    const ev = new TouchStartEvent<Button>(x, y, pointerId, time);
    ev.target = this;
    for (const callback of this.touchStartListeners) {
      callback(ev);
      if (ev._trackHandler) return ev._trackHandler;
    }
    return null;
  }
}

class Board {
  zoom: f64 = 2;
  readonly _touchStartListeners: ((ev: TouchStartEvent2D<Board>) => void)[] = [];
  addEventListener(channel: string, callback: (ev: TouchStartEvent2D<Board>) => void): void {
    if (channel === "touchstart" && !this._touchStartListeners.includes(callback)) this._touchStartListeners.push(callback);
  }
  removeEventListener(channel: string, callback: (ev: TouchStartEvent2D<Board>) => void): void {
    const i = channel === "touchstart" ? this._touchStartListeners.indexOf(callback) : -1;
    if (i >= 0) this._touchStartListeners.splice(i, 1);
  }
  _emitTouchStart(pointerId: number, x: number, y: number, time: number): TrackHandler | null {
    const ev = new TouchStartEvent2D<Board>(x, y, pointerId, time);
    ev.worldX = (x - 480) / this.zoom;
    ev.worldY = (300 - y) / this.zoom;
    for (const callback of this._touchStartListeners.slice()) {
      callback(ev);
      if (ev._trackHandler) return ev._trackHandler;
    }
    return null;
  }
}

let pins = new Map<number, Button>();
const trackers = new Map<number, TrackHandler>();
let board: Board | null = null;
let inputPulse = 0;

const trackAnswer = (pointerId: number, handler: TrackHandler | null | undefined): number => {
  if (!handler) return 0;
  trackers.set(pointerId, handler);
  return handler.onMove ? 3 : 1;
};

/** The button an event of somebody's doing is for. */
const acted = (id: number): Button | undefined => { inputPulse++; return pins.get(id); };

/** The pointer's tracker, which follows it no more. */
const untrack = (pointerId: number): TrackHandler | undefined => {
  inputPulse++;
  const t = trackers.get(pointerId);
  trackers.delete(pointerId);
  return t;
};

interface TreeEvents {
  touchStart(id: number, pointer: number, x: f64, y: f64, time: f64): number;
  click(id: number, pointer: number, x: f64, y: f64, time: f64): void;
  touchMove(pointer: number, x: f64, y: f64, dx: f64, dy: f64, time: f64): void;
  touchEnd(pointer: number, x: f64, y: f64, dx: f64, dy: f64, time: f64): void;
  sceneTouchStart(pointer: number, x: f64, y: f64, entity: number, time: f64): number;
}

// (The parameters annotated are those the SDK annotates: the numbers of an event made here.)
const events: TreeEvents = {
  touchStart(id, pointer, x, y, time) { return trackAnswer(pointer, acted(id)?._emitTouchStart(pointer, x, y, time)); },
  click(id, pointer, x, y, time) { acted(id)?._emitClick(pointer, x, y, time); },
  touchMove(pointer, x: f64, y: f64, dx: f64, dy: f64, time: f64) { trackers.get(pointer)?.onMove?.(new TouchMoveEvent(x, y, dx, dy, time)); },
  touchEnd(pointer, x: f64, y: f64, dx: f64, dy: f64, time: f64) { untrack(pointer)?.onEnd?.(new TouchMoveEvent(x, y, dx, dy, time)); },
  sceneTouchStart(pointer, x, y, entity, time) {
    inputPulse++;
    return trackAnswer(pointer, board?._emitTouchStart(pointer, x, y, time));
  },
};

// ---- the app ------------------------------------------------------------------------------------

class Totals {
  clicks: i32 = 0;
  held: f64 = 0;
  speed: f64 = 0;
  spread: f64 = 0;
  world: f64 = 0;
}

function cards(count: number, totals: Totals): void {
  pins = new Map();
  for (let i = 0; i < count; i++) {
    let pressed: f64 = 0;
    const card = new Button()
      .onTouchStart((ev: TouchStartEvent<Button>) => { pressed = ev.time; })
      .onClick((ev: ClickEvent<Button>) => { totals.clicks++; totals.held += ev.time - pressed; });
    if (i % 3 === 0) card.onClick((ev: ClickEvent<Button>) => { totals.world += ev.clientX * 0.001; });
    card.id = i + 1;
    pins.set(card.id, card);
  }
}

function dragged(totals: Totals): Button {
  return new Button().onTouchStart((ev: TouchStartEvent<Button>) => {
    let last: f64 = ev.time, left: f64 = 0, peak: f64 = 0;
    ev.track({
      onMove(pos: TouchMoveEvent) {
        const dt = pos.time - last;
        if (dt > 0) {
          const v = Math.sqrt(pos.deltaX * pos.deltaX + pos.deltaY * pos.deltaY) / dt;
          peak = v > peak ? v : peak * 0.95;
        }
        last = pos.time;
        left = pos.clientX - ev.clientX;
      },
      onEnd(pos: TouchMoveEvent) {
        totals.speed += peak;
        totals.held += pos.time - ev.time;
        totals.world += left * 0.01;
      },
    });
  });
}

interface Finger { id: i32; x: f64; y: f64 }

function pinched(totals: Totals): Button {
  const fingers: Finger[] = [];
  return new Button().onTouchStart((ev: TouchStartEvent<Button>) => {
    const finger: Finger = { id: ev.pointerId, x: ev.clientX, y: ev.clientY };
    fingers.push(finger);
    ev.track({
      onMove: (pos: TouchMoveEvent) => {
        finger.x = pos.clientX;
        finger.y = pos.clientY;
        if (fingers.length === 2) {
          const dx = fingers[0].x - fingers[1].x, dy = fingers[0].y - fingers[1].y;
          totals.spread += Math.sqrt(dx * dx + dy * dy) * 0.001;
        }
      },
      onEnd: () => { fingers.splice(fingers.indexOf(finger), 1); },
    });
  });
}

// ---- the host -------------------------------------------------------------------------------------

// It reads the functions once and calls each as a value, with no `this`.
let touchStart: TreeEvents["touchStart"], click: TreeEvents["click"], touchMove: TreeEvents["touchMove"],
  touchEnd: TreeEvents["touchEnd"], sceneTouchStart: TreeEvents["sceneTouchStart"];

function setEvents(events: TreeEvents): void {
  touchStart = events.touchStart;
  click = events.click;
  touchMove = events.touchMove;
  touchEnd = events.touchEnd;
  sceneTouchStart = events.sceneTouchStart;
}

let clock = 1000.25;

/** The rest of a gesture whose start was answered `tracked`. */
function gesture(tracked: number, pointer: number, moves: number, x: number, y: number): void {
  for (let i = 0; i < moves; i++) {
    const dx = (i & 7) - 2.5, dy = (i & 3) - 1.5;
    x += dx;
    y += dy;
    clock += 4.125;
    if (tracked & 2) touchMove(pointer, x, y, dx, dy, clock);
  }
  clock += 4.125;
  if (tracked) touchEnd(pointer, x, y, 0, 0, clock);
}

function main(): number {
  setEvents(events);
  const totals = new Totals();
  for (let screen = 0; screen < 60; screen++) {
    cards(120, totals);
    for (let tap = 0; tap < 600; tap++) {
      const id = ((tap * 7) % 120) + 1;
      gesture(touchStart(id, 1, 100 + id, 200, clock), 1, 0, 100 + id, 200);
      click(id, 1, 100 + id, 200, clock);
    }
  }
  pins = new Map([[1, dragged(totals)], [2, pinched(totals)]]);
  for (let k = 0; k < 1200; k++) gesture(touchStart(1, 1, 300, 300, clock), 1, 120, 300, 300);
  for (let k = 0; k < 400; k++) {
    touchStart(2, 1, 200, 300, clock);
    touchStart(2, 2, 400, 300, clock);
    for (let i = 0; i < 120; i++) {
      clock += 4.125;
      touchMove(1, 200 - i * 0.5, 300, -0.5, 0, clock);
      touchMove(2, 400 + i * 0.5, 300, 0.5, 0, clock);
    }
    touchEnd(1, 140, 300, 0, 0, clock);
    touchEnd(2, 460, 300, 0, 0, clock);
  }
  board = new Board();
  board.addEventListener("touchstart", (ev: TouchStartEvent2D<Board>) => { totals.world += ev.worldX * 0.001; });
  for (let k = 0; k < 20000; k++) {
    const stroke = (ev: TouchStartEvent2D<Board>) => {
      const from: f64 = ev.time;
      let last: f64 = ev.worldX;
      ev.track({
        onMove(pos: TouchMoveEvent) { last += pos.deltaX * 0.5; },
        onEnd(pos: TouchMoveEvent) { totals.world += last * 0.001; totals.held += pos.time - from; },
      });
    };
    board.addEventListener("touchstart", stroke);
    gesture(sceneTouchStart(1, 300 + (k & 127), 200, 0, clock), 1, 4, 300 + (k & 127), 200);
    board.removeEventListener("touchstart", stroke);
  }
  return totals.clicks + totals.held + totals.speed + totals.spread + totals.world + inputPulse;
}
