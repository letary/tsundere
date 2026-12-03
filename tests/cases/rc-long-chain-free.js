// A linked list of 100,000 nodes and an array nested 100,000 deep, dropped at once.
let list = null;
for (let i = 0; i < 100000; i++) list = { next: list, v: i };
let n = 0;
for (let p = list; p !== null; p = p.next) n++;
list = null;
print(n);
let nest = [];
for (let i = 0; i < 100000; i++) nest = [nest];
nest = null;
print(1);
