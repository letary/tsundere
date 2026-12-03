// @uncaught: Uncaught boom
// A thrown value no handler catches ends the program: the CLI prints it after "Uncaught".
print("before");
throw "boom";
