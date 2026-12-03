// ToNumber of strings (StringToNumber) wherever a number is needed: unary `+` and `-`, the
// arithmetic operators, `+` without a string, bitwise operators, Math.sqrt. Whitespace is
// trimmed, empty is 0, decimal with an exponent, unsigned 0x / 0o / 0b, signed Infinity;
// anything else is NaN.
print(+"", +" ", +"\n\t 42 \r\n", +"  7 ﻿", +"  8 　", +"１");
print(+"12", +"-12", +"+12", +"012", +"00", +"0.5", +".5", +"5.", +"+.5e1", +"-.5E-1", +"1e3", +"1E+3");
print(+"0x1F", +"0X1f", +"0o17", +"0O17", +"0b101", +"0B11", +"0x", +"0o", +"0b2", +"0x1g", +"-0x10", +"+0x10");
print(+"Infinity", +"-Infinity", +"+Infinity", +"infinity", +"INFINITY", +"Infinityx", +"NaN", +"inf");
print(+"1_000", +"12px", +"1e", +"e1", +".", +"-", +"+", +"1.2.3", +"1e1.5", +" 1 2 ", +"0x 1");
print(+"1e400", +"-1e400", +"1e-400", 1 / +"-0", 1 / +"0", +"4.9e-324", +"1.7976931348623157e308");
print(+"0.1", +"0.30000000000000004", +"123456789012345678901234567890", +"9007199254740993");
print(+"0x1fffffffffffff", +"0x20000000000001", +"0x20000000000003", +"0xfffffffffffffffff");
print(-"5", -"", -" -3 ", -"x", -"0", "6" - "2", "6" * "2", "6" / "4", "7" % "4", "2" - 1);
print("3" * true, "3" - null, "3" * undefined, null - "1", true + +"1", +"3" + +"4");
print("0x10" | 0, "3.7" | 0, "-3.7" | 0, ~"5", "-1" >>> 0, "1" << "4", "256" >> "2", "a" | 0, "" ^ 7);
print(Math.sqrt("16"), Math.sqrt(" 2.25 "), Math.sqrt("x"), Math.sqrt(""));
let k = "5";
k++;
print(k, typeof k);
let m = "5";
m -= 1;
print(m, typeof m);
const arr = [0, 10, 20, 30];
print(arr[+"2"], arr["1" * 1]);
