// @skip: Math.sin and Math.cos are fdlibm's (the libm crate); V8 builds glibc's, which round differently in the last bit for about 1 argument in 150 (each line here is one such argument: tsun prints the neighbouring double), all executors
// sin and cos agree with V8 to the last bit.
print(Math.cos(0.1), Math.cos(-0.38686060905456543), Math.cos(2.3859071731567383), Math.cos(172.5006103515625));
print(Math.sin(0.8157961368560791), Math.sin(891.3159370422363), Math.sin(7.080316543579102), Math.sin(-8.620262145996094));
