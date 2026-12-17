// bench/typed/events.ts without its types (what it measures is said there): an app's touch events
// as the LeCodes SDK delivers them.

class TouchStartEvent {
  type = "touchstart";
  pointerId = 0;
  clientX = 0;
  clientY = 0;
  time = 0;
  target;
  _trackHandler;
  constructor(clientX, clientY, pointerId, time) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.pointerId = pointerId;
    this.time = time;
  }
  track(handler) {
    this._trackHandler = handler;
  }
}

class TouchStartEvent2D extends TouchStartEvent {
  worldX = 0;
  worldY = 0;
}

class ClickEvent {
  type = "click";
  pointerId = 0;
  clientX = 0;
  clientY = 0;
  time = 0;
  target;
  constructor(clientX, clientY, pointerId, time) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.pointerId = pointerId;
    this.time = time;
  }
}

class TouchMoveEvent {
  clientX = 0;
  clientY = 0;
  deltaX = 0;
  deltaY = 0;
  time = 0;
  constructor(clientX, clientY, deltaX, deltaY, time) {
    this.clientX = clientX;
    this.clientY = clientY;
    this.deltaX = deltaX;
    this.deltaY = deltaY;
    this.time = time;
  }
}

class Button {
  id = 0;
  clickListeners = [];
  touchStartListeners = [];
  onClick(callback) {
    this.clickListeners.push(callback);
    return this;
  }
  onTouchStart(callback) {
    this.touchStartListeners.push(callback);
    return this;
  }
  _emitClick(pointerId, x, y, time) {
    const ev = new ClickEvent(x, y, pointerId, time);
    ev.target = this;
    for (const callback of this.clickListeners)
      callback(ev);
  }
  _emitTouchStart(pointerId, x, y, time) {
    const ev = new TouchStartEvent(x, y, pointerId, time);
    ev.target = this;
    for (const callback of this.touchStartListeners) {
      callback(ev);
      if (ev._trackHandler)
        return ev._trackHandler;
    }
    return null;
  }
}

class Board {
  zoom = 2;
  _touchStartListeners = [];
  addEventListener(channel, callback) {
    if (channel === "touchstart" && !this._touchStartListeners.includes(callback))
      this._touchStartListeners.push(callback);
  }
  removeEventListener(channel, callback) {
    const i = channel === "touchstart" ? this._touchStartListeners.indexOf(callback) : -1;
    if (i >= 0)
      this._touchStartListeners.splice(i, 1);
  }
  _emitTouchStart(pointerId, x, y, time) {
    const ev = new TouchStartEvent2D(x, y, pointerId, time);
    ev.worldX = (x - 480) / this.zoom;
    ev.worldY = (300 - y) / this.zoom;
    for (const callback of this._touchStartListeners.slice()) {
      callback(ev);
      if (ev._trackHandler)
        return ev._trackHandler;
    }
    return null;
  }
}
let pins = new Map;
const trackers = new Map;
let board = null;
let inputPulse = 0;
const trackAnswer = (pointerId, handler) => {
  if (!handler)
    return 0;
  trackers.set(pointerId, handler);
  return handler.onMove ? 3 : 1;
};
const acted = (id) => {
  inputPulse++;
  return pins.get(id);
};
const untrack = (pointerId) => {
  inputPulse++;
  const t = trackers.get(pointerId);
  trackers.delete(pointerId);
  return t;
};
const events = {
  touchStart(id, pointer, x, y, time) {
    return trackAnswer(pointer, acted(id)?._emitTouchStart(pointer, x, y, time));
  },
  click(id, pointer, x, y, time) {
    acted(id)?._emitClick(pointer, x, y, time);
  },
  touchMove(pointer, x, y, dx, dy, time) {
    trackers.get(pointer)?.onMove?.(new TouchMoveEvent(x, y, dx, dy, time));
  },
  touchEnd(pointer, x, y, dx, dy, time) {
    untrack(pointer)?.onEnd?.(new TouchMoveEvent(x, y, dx, dy, time));
  },
  sceneTouchStart(pointer, x, y, entity, time) {
    inputPulse++;
    return trackAnswer(pointer, board?._emitTouchStart(pointer, x, y, time));
  }
};

class Totals {
  clicks = 0;
  held = 0;
  speed = 0;
  spread = 0;
  world = 0;
}
function cards(count, totals) {
  pins = new Map;
  for (let i = 0;i < count; i++) {
    let pressed = 0;
    const card = new Button().onTouchStart((ev) => {
      pressed = ev.time;
    }).onClick((ev) => {
      totals.clicks++;
      totals.held += ev.time - pressed;
    });
    if (i % 3 === 0)
      card.onClick((ev) => {
        totals.world += ev.clientX * 0.001;
      });
    card.id = i + 1;
    pins.set(card.id, card);
  }
}
function dragged(totals) {
  return new Button().onTouchStart((ev) => {
    let last = ev.time, left = 0, peak = 0;
    ev.track({
      onMove(pos) {
        const dt = pos.time - last;
        if (dt > 0) {
          const v = Math.sqrt(pos.deltaX * pos.deltaX + pos.deltaY * pos.deltaY) / dt;
          peak = v > peak ? v : peak * 0.95;
        }
        last = pos.time;
        left = pos.clientX - ev.clientX;
      },
      onEnd(pos) {
        totals.speed += peak;
        totals.held += pos.time - ev.time;
        totals.world += left * 0.01;
      }
    });
  });
}
function pinched(totals) {
  const fingers = [];
  return new Button().onTouchStart((ev) => {
    const finger = { id: ev.pointerId, x: ev.clientX, y: ev.clientY };
    fingers.push(finger);
    ev.track({
      onMove: (pos) => {
        finger.x = pos.clientX;
        finger.y = pos.clientY;
        if (fingers.length === 2) {
          const dx = fingers[0].x - fingers[1].x, dy = fingers[0].y - fingers[1].y;
          totals.spread += Math.sqrt(dx * dx + dy * dy) * 0.001;
        }
      },
      onEnd: () => {
        fingers.splice(fingers.indexOf(finger), 1);
      }
    });
  });
}
let touchStart, click, touchMove, touchEnd, sceneTouchStart;
function setEvents(events) {
  touchStart = events.touchStart;
  click = events.click;
  touchMove = events.touchMove;
  touchEnd = events.touchEnd;
  sceneTouchStart = events.sceneTouchStart;
}
let clock = 1000.25;
function gesture(tracked, pointer, moves, x, y) {
  for (let i = 0;i < moves; i++) {
    const dx = (i & 7) - 2.5, dy = (i & 3) - 1.5;
    x += dx;
    y += dy;
    clock += 4.125;
    if (tracked & 2)
      touchMove(pointer, x, y, dx, dy, clock);
  }
  clock += 4.125;
  if (tracked)
    touchEnd(pointer, x, y, 0, 0, clock);
}
function main() {
  setEvents(events);
  const totals = new Totals;
  for (let screen = 0;screen < 60; screen++) {
    cards(120, totals);
    for (let tap = 0;tap < 600; tap++) {
      const id = tap * 7 % 120 + 1;
      gesture(touchStart(id, 1, 100 + id, 200, clock), 1, 0, 100 + id, 200);
      click(id, 1, 100 + id, 200, clock);
    }
  }
  pins = new Map([[1, dragged(totals)], [2, pinched(totals)]]);
  for (let k = 0;k < 1200; k++)
    gesture(touchStart(1, 1, 300, 300, clock), 1, 120, 300, 300);
  for (let k = 0;k < 400; k++) {
    touchStart(2, 1, 200, 300, clock);
    touchStart(2, 2, 400, 300, clock);
    for (let i = 0;i < 120; i++) {
      clock += 4.125;
      touchMove(1, 200 - i * 0.5, 300, -0.5, 0, clock);
      touchMove(2, 400 + i * 0.5, 300, 0.5, 0, clock);
    }
    touchEnd(1, 140, 300, 0, 0, clock);
    touchEnd(2, 460, 300, 0, 0, clock);
  }
  board = new Board;
  board.addEventListener("touchstart", (ev) => {
    totals.world += ev.worldX * 0.001;
  });
  for (let k = 0;k < 20000; k++) {
    const stroke = (ev) => {
      const from = ev.time;
      let last = ev.worldX;
      ev.track({
        onMove(pos) {
          last += pos.deltaX * 0.5;
        },
        onEnd(pos) {
          totals.world += last * 0.001;
          totals.held += pos.time - from;
        }
      });
    };
    board.addEventListener("touchstart", stroke);
    gesture(sceneTouchStart(1, 300 + (k & 127), 200, 0, clock), 1, 4, 300 + (k & 127), 200);
    board.removeEventListener("touchstart", stroke);
  }
  return totals.clicks + totals.held + totals.speed + totals.spread + totals.world + inputPulse;
}
