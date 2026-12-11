import { writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const packageRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const normalize = (name) => name.replaceAll("_", "").toLowerCase();
const quote = JSON.stringify;

class IncompatibleBindingType extends Error {}

export async function generateBindingConverters(bindingsPath) {
  const protocolPath = resolve(packageRoot, "../truapi/dist/index.d.ts");
  const hostPath = resolve(packageRoot, "src/generated/host-callbacks.ts");
  const program = ts.createProgram([bindingsPath, protocolPath, hostPath], {
    target: ts.ScriptTarget.ES2022,
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    strict: true,
    skipLibCheck: true,
    types: [],
  });
  const checker = program.getTypeChecker();
  function exportsOf(path) {
    const source = program.getSourceFile(path);
    if (!source) throw new Error(`Missing converter input ${path}`);
    const module = checker.getSymbolAtLocation(source);
    return new Map(
      checker.getExportsOfModule(module).map((symbol) => {
        const target =
          symbol.flags & ts.SymbolFlags.Alias
            ? checker.getAliasedSymbol(symbol)
            : symbol;
        return [
          symbol.name,
          {
            symbol: target,
            type: checker.getDeclaredTypeOfSymbol(target),
            source,
          },
        ];
      }),
    );
  }
  const native = exportsOf(bindingsPath);
  const client = new Map([
    ...[...exportsOf(protocolPath)].map(([name, value]) => [
      name,
      { ...value, namespace: "Protocol" },
    ]),
    ...[...exportsOf(hostPath)].map(([name, value]) => [
      name,
      { ...value, namespace: "Host" },
    ]),
  ]);
  const pairs = new Map(
    [...native].flatMap(([name, value]) => {
      const other = client.get(name);
      return other &&
        !(value.type.flags & ts.TypeFlags.Any) &&
        !(other.type.flags & ts.TypeFlags.Any)
        ? [[name, { native: value, client: other }]]
        : [];
    }),
  );
  const emitted = new Map();
  const skipped = [];
  const pending = new Set();
  const bindingMembers = new Set();
  const typeName = (type) =>
    checker.typeToString(type, undefined, ts.TypeFormatFlags.NoTruncation);
  const isString = (type) => Boolean(type.flags & ts.TypeFlags.StringLike);
  const isBigInt = (type) => Boolean(type.flags & ts.TypeFlags.BigIntLike);
  const isBytes = (type) => type.symbol?.name === "Uint8Array";
  const members = (type) => (type.isUnion() ? type.types : [type]);
  const propertyType = (type, name) => {
    const property = type.getProperty(name);
    return property
      ? checker.getTypeOfSymbolAtLocation(
          property,
          property.valueDeclaration ?? property.declarations[0],
        )
      : undefined;
  };
  const withoutUndefined = (type) =>
    members(type).filter((part) => !(part.flags & ts.TypeFlags.Undefined));
  function counterpart(source, target, direction) {
    for (const [name, pair] of pairs) {
      if (
        pair[direction === "from" ? "native" : "client"].type === source &&
        pair[direction === "from" ? "client" : "native"].type === target
      )
        return name;
    }
  }
  function convert(source, target, value, direction, current, top = false) {
    if (!source || !target)
      throw new IncompatibleBindingType(`Missing payload in ${current}`);
    if (checker.isTypeAssignableTo(source, target)) return value;
    const name = counterpart(source, target, direction);
    if (!top && name) {
      emit(name);
      return `${direction}${name}(${value})`;
    }
    if (top && current === "BulletinCid") {
      const helper =
        direction === "from" ? "bulletinCidDigest" : "bulletinCidFromDigest";
      bindingMembers.add(helper);
      return direction === "from"
        ? `{ digest: bindings.${helper}(${value}) }`
        : `bindings.${helper}(${value}.digest)`;
    }
    const sourceOptional =
      withoutUndefined(source).length < members(source).length;
    const targetOptional =
      withoutUndefined(target).length < members(target).length;
    if (sourceOptional) {
      if (!targetOptional)
        throw new IncompatibleBindingType(`Incompatible optional ${current}`);
      return `${value} === undefined ? undefined : ${convert(checker.getNonNullableType(source), checker.getNonNullableType(target), value, direction, current)}`;
    }
    if (targetOptional)
      return convert(
        source,
        checker.getNonNullableType(target),
        value,
        direction,
        current,
      );
    if (isBytes(source) && isString(target)) return `bytesToHex(${value})`;
    if (isString(source) && isBytes(target)) return `hexToBytes(${value})`;
    if (isString(source) && isBigInt(target)) return `BigInt(${value})`;
    if (isBigInt(source) && isString(target)) return `${value}.toString()`;
    if (
      isBigInt(target) &&
      members(source).every(
        (part) =>
          part.flags & (ts.TypeFlags.NumberLike | ts.TypeFlags.BigIntLike),
      )
    )
      return `BigInt(${value})`;
    if (checker.isArrayType(source) && checker.isTupleType(target)) {
      return `[${checker
        .getTypeArguments(target)
        .map((part, index) =>
          convert(
            source.getNumberIndexType(),
            part,
            `${value}[${index}]`,
            direction,
            current,
          ),
        )
        .join(", ")}]`;
    }
    if (checker.isTupleType(source) && checker.isArrayType(target)) {
      return `[${checker
        .getTypeArguments(source)
        .map((part, index) =>
          convert(
            part,
            target.getNumberIndexType(),
            `${value}[${index}]`,
            direction,
            current,
          ),
        )
        .join(", ")}]`;
    }
    if (checker.isTupleType(source) && !checker.isTupleType(target)) {
      const elements = checker.getTypeArguments(source);
      if (elements.length === 1)
        return convert(elements[0], target, `${value}[0]`, direction, current);
    }
    if (!checker.isTupleType(source) && checker.isTupleType(target)) {
      const elements = checker.getTypeArguments(target);
      if (elements.length === 1)
        return `[${convert(source, elements[0], value, direction, current)}]`;
    }
    if (checker.isTupleType(source) && checker.isTupleType(target)) {
      const sourceElements = checker.getTypeArguments(source);
      const targetElements = checker.getTypeArguments(target);
      if (sourceElements.length !== targetElements.length)
        throw new IncompatibleBindingType(`Tuple length ${current}`);
      return `[${sourceElements.map((item, index) => convert(item, targetElements[index], `${value}[${index}]`, direction, current)).join(", ")}]`;
    }
    if (checker.isArrayType(source) && checker.isArrayType(target)) {
      return `${value}.map((item) => ${convert(source.getNumberIndexType(), target.getNumberIndexType(), "item", direction, current)})`;
    }
    const sourceVariants = members(source);
    const targetVariants = members(target);
    if (
      sourceVariants.every(
        (variant) =>
          propertyType(variant, "tag") ||
          variant.flags & ts.TypeFlags.StringLiteral,
      ) &&
      targetVariants.every(
        (variant) =>
          propertyType(variant, "tag") ||
          variant.flags & ts.TypeFlags.StringLiteral,
      ) &&
      [...sourceVariants, ...targetVariants].some((variant) =>
        propertyType(variant, "tag"),
      )
    ) {
      const nativeValue = direction === "to" ? target : source;
      const tagType = propertyType(members(nativeValue)[0], "tag");
      const owner =
        nativeValue.aliasSymbol?.name ??
        tagType?.symbol?.parent?.name?.replace(/_Tags$/, "");
      if (!owner || !native.has(owner))
        throw new IncompatibleBindingType(`Missing enum owner ${current}`);
      bindingMembers.add(owner);
      const cases = sourceVariants.map((variant) => {
        const sourceTag = propertyType(variant, "tag")?.value ?? variant.value;
        const targetVariant = targetVariants.find(
          (candidate) =>
            normalize(
              propertyType(candidate, "tag")?.value ?? candidate.value,
            ) === normalize(sourceTag),
        );
        if (!targetVariant)
          throw new IncompatibleBindingType(
            `Missing variant ${current}.${sourceTag}`,
          );
        const targetTag =
          propertyType(targetVariant, "tag")?.value ?? targetVariant.value;
        const sourcePayload = propertyType(
          variant,
          direction === "from" ? "inner" : "value",
        );
        const targetPayload = propertyType(
          targetVariant,
          direction === "from" ? "value" : "inner",
        );
        let result;
        if (direction === "from") {
          const tuple =
            sourcePayload && checker.isTupleType(sourcePayload)
              ? checker.getTypeArguments(sourcePayload)
              : undefined;
          const payloadType = tuple?.length === 1 ? tuple[0] : sourcePayload;
          const payloadValue =
            tuple?.length === 1 ? `${value}.inner[0]` : `${value}.inner`;
          result =
            targetVariant.flags & ts.TypeFlags.StringLiteral
              ? quote(targetTag)
              : `{ tag: ${quote(targetTag)}${targetPayload && !(targetPayload.flags & ts.TypeFlags.Undefined) ? `, value: ${convert(payloadType, targetPayload, payloadValue, direction, current)}` : ""} }`;
        } else {
          let args = "";
          if (targetPayload) {
            if (checker.isTupleType(targetPayload)) {
              const elements = checker.getTypeArguments(targetPayload);
              const sourceElements =
                elements.length === 1
                  ? [sourcePayload]
                  : checker.getTypeArguments(sourcePayload);
              if (elements.length !== sourceElements.length)
                throw new IncompatibleBindingType(
                  `Variant tuple ${current}.${sourceTag}`,
                );
              args = elements
                .map((item, index) =>
                  convert(
                    sourceElements[index],
                    item,
                    `${value}.value${elements.length === 1 ? "" : `[${index}]`}`,
                    direction,
                    current,
                  ),
                )
                .join(", ");
            } else {
              args = convert(
                sourcePayload,
                targetPayload,
                `${value}.value`,
                direction,
                current,
              );
            }
          }
          result = `new bindings.${owner}.${targetTag}(${args})`;
        }
        const condition =
          direction === "from"
            ? `bindings.${owner}.${sourceTag}.instanceOf(${value})`
            : variant.flags & ts.TypeFlags.StringLiteral
              ? `${value} === ${quote(sourceTag)}`
              : `typeof ${value} !== "string" && ${value}.tag === ${quote(sourceTag)}`;
        return `if (${condition}) return ${result};`;
      });
      const returnType =
        target.flags & ts.TypeFlags.StringLiteral
          ? `: ${quote(target.value)}`
          : "";
      return `(()${returnType} => { ${cases.join(" ")} throw new Error("Unknown ${owner} variant"); })()`;
    }
    const nativeType = direction === "from" ? source : target;
    const clientType = direction === "from" ? target : source;
    const enumSymbol = nativeType.aliasSymbol ?? nativeType.symbol;
    const declaration = enumSymbol?.declarations?.find(ts.isEnumDeclaration);
    if (declaration && members(clientType).every(isString)) {
      const values = members(clientType).map((part) => part.value);
      const owner = declaration.name.text;
      bindingMembers.add(owner);
      const cases = declaration.members.map((member) => {
        const enumName = member.name.getText().replaceAll('"', "");
        const clientName = values.find(
          (candidate) => normalize(candidate) === normalize(enumName),
        );
        if (clientName === undefined)
          throw new IncompatibleBindingType(
            `Missing flat variant ${current}.${enumName}`,
          );
        return direction === "from"
          ? `case bindings.${owner}.${enumName}: return ${quote(clientName)};`
          : `case ${quote(clientName)}: return bindings.${owner}.${enumName};`;
      });
      return `(() => { switch (${value}) { ${cases.join(" ")} } throw new Error("Unknown ${owner} variant"); })()`;
    }
    if (
      source.flags & ts.TypeFlags.Object &&
      target.flags & ts.TypeFlags.Object
    ) {
      const fields = target.getProperties().map((field) => {
        const sourceField = source.getProperty(field.name);
        if (!sourceField)
          throw new IncompatibleBindingType(
            `Missing field ${current}.${field.name}`,
          );
        return `${field.name}: ${convert(propertyType(source, field.name), propertyType(target, field.name), `${value}.${field.name}`, direction, current)}`;
      });
      return `{ ${fields.join(", ")} }`;
    }
    throw new IncompatibleBindingType(
      `Unsupported ${current}: ${typeName(source)} -> ${typeName(target)}`,
    );
  }
  function emit(name) {
    if (emitted.has(name) || pending.has(name)) return;
    pending.add(name);
    try {
      const pair = pairs.get(name);
      const from = convert(
        pair.native.type,
        pair.client.type,
        "value",
        "from",
        name,
        true,
      );
      const to = convert(
        pair.client.type,
        pair.native.type,
        "value",
        "to",
        name,
        true,
      );
      emitted.set(
        name,
        `function from${name}(value: Native.${name}): ${pair.client.namespace}.${name} { return ${from}; }\nfunction to${name}(value: ${pair.client.namespace}.${name}): Native.${name} { return ${to}; }`,
      );
    } finally {
      pending.delete(name);
    }
  }
  for (const name of pairs.keys()) {
    const completed = new Set(emitted.keys());
    const used = new Set(bindingMembers);
    try {
      emit(name);
    } catch (error) {
      if (!(error instanceof IncompatibleBindingType)) throw error;
      skipped.push({ name, reason: error.message });
      for (const key of emitted.keys())
        if (!completed.has(key)) emitted.delete(key);
      for (const key of bindingMembers)
        if (!used.has(key)) bindingMembers.delete(key);
    }
  }
  const output = `// Generated from the UniFFI and protocol TypeScript declarations.\nimport type * as Native from "../wasm/web/truapi.js";\nimport type * as Protocol from "@parity/truapi";\nimport type * as Host from "./host-callbacks.js";\nimport { bytesToHex, hexToBytes } from "@parity/truapi/scale";\n\nexport function createBindingConverters(bindings: Pick<typeof Native, ${[...bindingMembers].map(quote).join(" | ") || "never"}>) {\n${[...emitted.values()].join("\n")}\nreturn { ${[...emitted.keys()].flatMap((name) => [`from${name}`, `to${name}`]).join(", ")} };\n}\n`;
  await writeFile(
    resolve(dirname(bindingsPath), "conversion-report.json"),
    JSON.stringify(skipped, null, 2),
  );
  await writeFile(
    resolve(packageRoot, "src/generated/binding-converters.ts"),
    output,
  );
}
