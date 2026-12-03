// An object against a primitive under `==` converts the object first (ToPrimitive: valueOf, then
// toString), also through a boolean.
const arr = [1];
const o = { valueOf: function () { return 7; } };
print(arr == 1, arr == "1", o == 8, o == "7");
