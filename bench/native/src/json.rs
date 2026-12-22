//! bench/json.js: a document of records written as JSON text and read back, over and over, with
//! `serde_json`'s dynamic `Value` (its objects keeping their keys in order, as a JS object does):
//! what a program that does not know the document's type does. A number that is an integer is
//! held as one, so its text is JS's (`5`, not `5.0`).
use serde_json::{Map, Number, Value, json};
use std::hint::black_box;

/// A JS number as a JSON value: an integer when it is one.
fn number(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9007199254740992.0 { Value::Number(Number::from(x as i64)) } else { json!(x) }
}

fn make_document(n: i64) -> Value {
    let mut items = Vec::new();
    for i in 0..n {
        let mut owner = Map::new();
        owner.insert("id".to_string(), json!(i % 17));
        owner.insert("name".to_string(), json!(format!("user{}", i % 17)));
        owner.insert("active".to_string(), json!(i % 2 == 0));
        let mut item = Map::new();
        item.insert("id".to_string(), json!(i));
        item.insert("name".to_string(), json!(format!("item {i}")));
        item.insert("price".to_string(), number(i as f64 * 1.25));
        item.insert("tags".to_string(), json!(["a", "b", "c"]));
        item.insert("owner".to_string(), Value::Object(owner));
        item.insert("note".to_string(), Value::Null);
        items.push(Value::Object(item));
    }
    let mut doc = Map::new();
    doc.insert("ok".to_string(), json!(true));
    doc.insert("total".to_string(), json!(n));
    doc.insert("items".to_string(), Value::Array(items));
    Value::Object(doc)
}

pub fn main() -> f64 {
    let mut doc = make_document(black_box(2000));
    let mut checksum = 0.0;
    for round in 0..black_box(150usize) {
        let text = serde_json::to_string(&doc).unwrap();
        doc = serde_json::from_str(black_box(&text)).unwrap();
        let items = doc["items"].as_array_mut().unwrap();
        let at = (round * 37) % items.len();
        let item = &mut items[at];
        item["price"] = number(item["price"].as_f64().unwrap() + 0.5);
        let tags = item["tags"].as_array_mut().unwrap();
        tags.push(json!(format!("r{}", round % 10)));
        let tags = tags.len();
        checksum += text.len() as f64 + item["owner"]["id"].as_f64().unwrap() + tags as f64;
    }
    checksum + doc["items"].as_array().unwrap().len() as f64 + if doc["ok"].as_bool().unwrap() { 1.0 } else { 0.0 }
}
