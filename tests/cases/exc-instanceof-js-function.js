// instanceof with an ordinary function: false for anything its prototype did not make.
function F() {}
print({} instanceof F, 1 instanceof F, [] instanceof F);
