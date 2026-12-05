// The resolve hook `loader.mjs` registers: `host:<bridge>` is the model module `<bridge>.mjs`.
export async function resolve(specifier, context, next) {
  if (specifier.startsWith("host:")) {
    return { url: new URL(`./${specifier.slice(5)}.mjs`, import.meta.url).href, shortCircuit: true };
  }
  return next(specifier, context);
}
