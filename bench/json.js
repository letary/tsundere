// JSON as a network program meets it: what an API answers with (2000 records, each with a
// number, a string, a price, an array of tags, a nested record and a null: 250 KB of text) is
// written with JSON.stringify and read back with JSON.parse, over and over; a record of each
// result is read and changed, so the next text is another one.
function makeDocument(n) {
  const items = [];
  for (let i = 0; i < n; i++) {
    items.push({
      id: i,
      name: "item " + i,
      price: i * 1.25,
      tags: ["a", "b", "c"],
      owner: { id: i % 17, name: "user" + (i % 17), active: i % 2 === 0 },
      note: null,
    });
  }
  return { ok: true, total: n, items };
}

function main() {
  let doc = makeDocument(2000);
  let checksum = 0;
  for (let round = 0; round < 150; round++) {
    const text = JSON.stringify(doc);
    doc = JSON.parse(text);
    const item = doc.items[(round * 37) % doc.items.length];
    item.price += 0.5;
    item.tags.push("r" + (round % 10));
    checksum += text.length + item.owner.id + item.tags.length;
  }
  return checksum + doc.items.length + (doc.ok ? 1 : 0);
}
