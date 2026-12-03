// @skip: a receiver is named by its constructor when that is a data property up its chain (#<Object> for an iterator, whose chain has Object.prototype's), where V8 names an iterator by its tag ([object Set Iterator]), all executors
const next = new Map().keys().next;
try {
  next.call(new Set().values());
} catch (e) {
  print(e.message);
}
