// App Intents schema 1, compared with Xcode's compile-time extractor. This consumes Swift's
// constants, including mangled names, for generated faces, native intents and widget configuration.
// intents-metadata.test.mjs compares widget output on iOS and watchOS.
let prefix = 'ExactIntents.';
const localized = key => ({ alternatives: [], key });
const availability = type => {
  const annotations = {};
  for (const a of type?.availabilityAttributes ?? []) {
    const platform = { iOS: 'IOS', macOS: 'MACOS' }[a.platform];
    if (!platform || !/^\d+(\.\d+)*$/.test(a.introducedVersion) || a.isUnavailable || a.isDeprecated
      || Object.keys(a).some(k => !['platform', 'introducedVersion', 'isUnavailable', 'isDeprecated'].includes(k))) fail(`unsupported availability for ${type.typeName}`);
    annotations[`LNPlatformName${platform}`] = { introducedVersion: a.introducedVersion };
  }
  return { ...annotations, LNPlatformNameWildcard: { introducedVersion: '*' } };
};
const visibility = () => ({ assistantOnly: false, isDiscoverable: true });
const primitive = typeIdentifier => ({ primitive: { wrapper: { typeIdentifier } } });
const entityValue = typeName => ({ entity: { wrapper: { typeName } } });
const fail = message => { throw new Error(`host/apple: intents metadata: ${message}`); };
const property = (type, name) => type.properties?.find(p => p.label === name && p.isStatic === 'true');
const raw = value => value?.valueKind === 'RawLiteral' && typeof value.value === 'string' ? value.value : fail('expected a constant string');
const argument = (value, label) => value?.value?.arguments?.find(a => a.label === label);
const boolean = (type, name, fallback) => {
  const p = property(type, name);
  if (!p) return fallback;
  if (p.type !== 'Swift.Bool' || p.valueKind !== 'RawLiteral' || !['true', 'false'].includes(p.value)) fail(`unsupported ${name} for ${type.typeName}`);
  return p.value === 'true';
};
const simple = type => type.typeName.slice(prefix.length);
const conforms = (type, name) => type.conformances?.includes(`AppIntents.${name}`);
const identity = type => ({ fullyQualifiedTypeName: type.typeName, mangledTypeName: type.mangledTypeName,
  mangledTypeNameByBundleIdentifier: {}, effectiveBundleIdentifiers: [], availabilityAnnotations: availability(type),
  requiredCapabilities: [], typeSpecificMetadata: [], visibilityMetadata: { ...visibility(), isDiscoverable: boolean(type, 'isDiscoverable', true) } });

// What a WidgetConfigurationIntent's action changes in an AppIntent's.
const WIDGET_PROTOCOL = 'com.apple.link.systemProtocol.WidgetConfiguration';

function parameter(p, entities, enums = {}) {
  const optional = /^Swift.Optional<(.+)>$/.exec(p.type), type = optional?.[1] ?? p.type;
  const id = { 'Swift.String': 0, 'Swift.Bool': 1, 'Swift.Int': 2, 'Swift.Double': 7 }[type];
  const own = type.startsWith(prefix) ? type.slice(prefix.length) : null;
  const entity = own ? entities[own] : null, enumeration = own ? enums[own] : null;
  if (enumeration) {
    if (p.valueKind !== 'InitCall' || p.value?.type !== `AppIntents.IntentParameter<${p.type}>`) fail(`missing parameter constants for ${p.label}`);
    // widgets.mjs gives every row a default (the manifest's, or its first value); Xcode records its raw value.
    const fallback = argument(p, 'default'), rawDefault = fallback?.valueKind === 'Enum' ? enumeration.rawValues[fallback.value?.name] : undefined;
    if (rawDefault == null) fail(`invalid default for ${p.label}`);
    return { capabilities: 1, dynamicOptionsSupport: 0, inputConnectionBehavior: 0, isInput: false, isOptional: !!optional,
      name: p.label, resolvableInputTypes: [], title: localized(raw(argument(p, 'title'))),
      typeSpecificMetadata: ['LNValueTypeSpecificMetadataKeyDefaultValue', { string: { wrapper: rawDefault } }],
      valueType: { linkEnumeration: { wrapper: { identifier: own } } } };
  }
  const file = type === 'AppIntents.IntentFile';
  if (id == null && !entity && !file) fail(`unsupported parameter type ${p.type}`);
  if (p.valueKind !== 'InitCall' || p.value?.type !== `AppIntents.IntentParameter<${p.type}>`) fail(`missing parameter constants for ${p.label}`);
  const fileType = { intents: { wrapper: { typeIdentifier: 12 } } };
  const inputTypes = file ? [fileType] : entity ? [] : type === 'Swift.String' ? [primitive(0), { array: { wrapper: { capabilities: 3, memberValueType: primitive(2) } } }, primitive(2)]
    : (type === 'Swift.Bool' ? [1] : type === 'Swift.Double' ? [2, 0, 7] : optional ? [7, 0, 2] : [0, 2, 7]).map(primitive);
  const fallback = argument(p, 'default'), hasDefault = fallback && fallback.valueKind !== 'NilLiteral';
  let metadata = [];
  if (hasDefault) {
    if (id == null || fallback.valueKind !== 'RawLiteral' || typeof fallback.value !== 'string') fail(`unsupported default for ${p.label}`);
    const value = type === 'Swift.String' ? fallback.value : type === 'Swift.Bool' ? { true: 1, false: 0 }[fallback.value] : Number(fallback.value);
    if (type !== 'Swift.String' && (!Number.isFinite(value) || !fallback.value.length || (type === 'Swift.Int' && !Number.isSafeInteger(value)))) fail(`unsupported default for ${p.label}`);
    const kind = type === 'Swift.String' ? 'string' : type === 'Swift.Double' ? 'double' : 'int';
    metadata = ['LNValueTypeSpecificMetadataKeyDefaultValue', { [kind]: { wrapper: value } }];
  }
  if (file) {
    const types = argument(p, 'supportedContentTypes');
    if (types?.valueKind !== 'Array' || !types.value.length) fail(`missing file content types for ${p.label}`);
    const elements = types.value.map(t => {
      if (t.valueKind === 'MemberReference' && t.value?.baseType === 'UniformTypeIdentifiers.UTType') {
        const identifier = { image: 'public.image', png: 'public.png', jpeg: 'public.jpeg', heic: 'public.heic', heif: 'public.heif', data: 'public.data' }[t.value.memberLabel];
        if (identifier) return { string: { wrapper: identifier } };
      }
      if (t.valueKind === 'InitCall' && t.value?.type === 'UniformTypeIdentifiers.UTType') return { string: { wrapper: raw(argument(t, 'importedAs')) } };
      fail(`unsupported file content type for ${p.label}`);
    });
    metadata = ['LNValueTypeMetadataKeyFileSupportedTypes', { array: { elements } }];
  }
  const description = argument(p, 'description'), described = description && description.valueKind !== 'NilLiteral';
  return { capabilities: hasDefault ? 1 : 0, dynamicOptionsSupport: entity ? 2 : 0, inputConnectionBehavior: 0, isInput: false, isOptional: !!optional,
    name: p.label, ...(described ? { parameterDescription: localized(raw(description)) } : {}),
    resolvableInputTypes: inputTypes.map(valueType => ({ kindValue: 0, valueType })),
    title: localized(raw(argument(p, 'title'))), typeSpecificMetadata: metadata, valueType: file ? fileType : entity ? entityValue(entity.typeName) : primitive(id) };
}

function shortcutPhrase(value, action) {
  if (value.valueKind !== 'InterpolatedStringLiteral') fail('expected an interpolated shortcut phrase');
  return localized(value.value.segments.map(segment => {
    if (segment.valueKind === 'RawLiteral') return raw(segment);
    if (segment.valueKind === 'Enum' && segment.value?.name === 'applicationName') return '${applicationName}';
    if (segment.valueKind === 'KeyPath') {
      const path = segment.value, name = path?.path?.slice(1);
      if (path?.rootType !== action.fullyQualifiedTypeName || !path.path.startsWith('$') || path.components?.length !== 1
        || path.components[0].label !== path.path || !action.parameters.some(p => p.name === name)) fail('invalid shortcut parameter reference');
      return '${' + name + '}';
    }
    fail(`unsupported shortcut interpolation ${segment.valueKind}`);
  }).join(''));
}

/** Generated and qualified native Swift declarations; unknown shapes fail the build. */
export function intentsMetadata(types, sdkMajor = 27, { module = 'ExactIntents' } = {}) {
  if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(module)) fail(`invalid module name ${module}`);
  prefix = `${module}.`;
  if (!Array.isArray(types)) fail('expected Swift constant values');
  if (![26, 27].includes(sdkMajor)) fail(`unqualified SDK generation ${sdkMajor}`);
  const names = new Set();
  for (const type of types) {
    if (!type.typeName?.startsWith(prefix) || !type.mangledTypeName || names.has(type.typeName)) fail('invalid or duplicate Swift type');
    names.add(type.typeName);
    if (!['AppIntent', 'AppEntity', 'EntityStringQuery', 'AppShortcutsProvider', 'AppEnum'].some(name => conforms(type, name))) fail(`unsupported conformer ${type.typeName}`);
  }
  const entities = {}, queries = {}, actions = {}, autoShortcuts = [], enums = {};
  // A String AppEnum (widgets.mjs's configuration rows): its cases by raw value, each with its constant title.
  for (const type of types.filter(type => conforms(type, 'AppEnum'))) {
    const rawType = type.associatedTypeAliases?.find(a => a.typeAliasName === 'RawValue')?.substitutedTypeName;
    if (type.kind !== 'enum' || rawType !== 'Swift.String' || !type.cases?.length) fail(`unsupported AppEnum ${type.typeName}`);
    const shown = property(type, 'caseDisplayRepresentations');
    if (shown?.valueKind !== 'Dictionary') fail(`missing case titles for ${type.typeName}`);
    const titles = new Map(shown.value.map(({ key, value }) => [key?.valueKind === 'Enum' ? key.value?.name : fail(`invalid case title key for ${type.typeName}`), raw(value)]));
    if (titles.size !== type.cases.length || type.cases.some(c => !titles.has(c.name) || typeof c.rawValue !== 'string')) fail(`incomplete case titles for ${type.typeName}`);
    const { requiredCapabilities, typeSpecificMetadata, ...common } = identity(type);
    enums[simple(type)] = { ...common, identifier: simple(type), displayTypeName: localized(raw(property(type, 'typeDisplayRepresentation'))),
      cases: type.cases.map(c => ({ identifier: c.rawValue, displayRepresentation: { title: localized(titles.get(c.name)) } })),
      assistantDefinedSchemas: [], ...(sdkMajor >= 27 ? { systemProtocolMetadata: [] } : {}), isSystem: false, rawValues: Object.fromEntries(type.cases.map(c => [c.name, c.rawValue])) };
  }
  for (const type of types.filter(type => conforms(type, 'AppEntity'))) {
    const query = property(type, 'defaultQuery')?.type;
    if (!types.some(t => t.typeName === query && conforms(t, 'EntityStringQuery'))) fail(`missing entity query for ${type.typeName}`);
    entities[simple(type)] = { ...identity(type), typeName: simple(type), displayTypeName: localized(raw(property(type, 'typeDisplayRepresentation'))),
      defaultQueryIdentifier: query, entitySyncMetadata: { entitySyncType: 0 }, properties: [], systemProtocolMetadata: [], systemProtocolMetadataV2: [],
      assistantDefinedSchemas: [], transient: false };
    if (sdkMajor === 26) { delete entities[simple(type)].entitySyncMetadata; delete entities[simple(type)].typeSpecificMetadata; }
  }
  for (const type of types.filter(type => conforms(type, 'EntityStringQuery'))) {
    const entity = Object.values(entities).find(e => e.defaultQueryIdentifier === type.typeName);
    if (!entity) fail(`unowned query ${type.typeName}`);
    queries[simple(type)] = { availabilityAnnotations: availability(type), capabilities: 70, defaultQueryForEntity: true, effectiveBundleIdentifiers: [],
      entityType: entity.typeName, fullyQualifiedIdentifier: type.typeName, identifier: simple(type), mangledTypeName: type.mangledTypeName,
      mangledTypeNameByBundleIdentifier: {}, parameters: [], queryType: simple(type), resultValueType: entityValue(entity.typeName), sortingOptions: [], visibilityMetadata: visibility() };
  }
  for (const type of types.filter(type => conforms(type, 'AppIntent'))) {
    for (const p of type.properties ?? []) {
      if (p.isStatic === 'true' && !['title', 'description', 'authenticationPolicy', 'openAppWhenRun', 'isDiscoverable', ...(conforms(type, 'WidgetConfigurationIntent') ? ['exactRecommendations', 'exactParameters', 'exactDigest'] : [])].includes(p.label)) fail(`unsupported ${p.label} for ${type.typeName}`);
      if (p.availabilityAttributes?.length) fail(`unsupported property availability for ${type.typeName}.${p.label}`);
    }
    const open = conforms(type, 'OpenIntent'), policy = property(type, 'authenticationPolicy');
    const auth = policy ? { alwaysAllowed: 0, requiresAuthentication: 1, requiresLocalDeviceAuthentication: 2 }[policy.value?.name] : 0;
    if (auth == null || (policy && policy.valueKind !== 'Enum')) fail(`unsupported authentication policy for ${type.typeName}`);
    const widget = conforms(type, 'WidgetConfigurationIntent');
    const opens = boolean(type, 'openAppWhenRun', open), discoverable = boolean(type, 'isDiscoverable', !widget);
    const parameters = (type.properties ?? []).filter(p => p.isStatic === 'false' && p.isComputed === 'true' && !p.label.startsWith('$') && p.valueKind === 'InitCall' && p.value?.type?.startsWith('AppIntents.IntentParameter<')).map(p => parameter(p, entities, widget ? enums : {}));
    // Every emitted @Parameter has one backing wrapper; none may be lost.
    if (parameters.length !== (type.properties ?? []).filter(p => p.isComputed === 'false' && p.label.startsWith('_') && p.value?.type?.startsWith('AppIntents.IntentParameter<')).length) fail(`incomplete parameters for ${type.typeName}`);
    const continuable = conforms(type, 'ForegroundContinuableIntent');
    if ((widget && open) || (continuable && (widget || open || opens))) fail(`unsupported intent protocol combination for ${type.typeName}`);
    const system = open ? ['com.apple.link.systemProtocol.OpenEntity'] : widget ? [WIDGET_PROTOCOL] : continuable ? ['com.apple.link.systemProtocol.ForegroundContinuable'] : [];
    const result = type.associatedTypeAliases?.find(a => a.typeAliasName === 'PerformResult');
    const resultReqs = result?.opaqueTypeProtocolRequirements ?? [];
    for (const req of resultReqs) {
      if (!['AppIntents.IntentResult', 'AppIntents.ProvidesDialog', 'AppIntents.ReturnsValue'].includes(req)) {
        fail(`unsupported result protocol ${req} for ${type.typeName}`);
      }
    }
    const dialog = resultReqs.includes('AppIntents.ProvidesDialog');
    const returnsValue = resultReqs.includes('AppIntents.ReturnsValue');
    const returned = returnsValue
      ? result.opaqueTypeSameTypeRequirements?.find(r => r.typeAliasName === 'AppIntents.IntentResult.Value')?.substitutedTypeName ?? null
      : null;
    if (returnsValue && returned !== 'Swift.String') fail(`unsupported result value ${returned ?? 'unknown'} for ${type.typeName}`);
    const systemMetadata = system.length ? [...system, { empty: {} }] : [];
    const description = property(type, 'description');
    actions[simple(type)] = { ...identity(type), identifier: simple(type), mangledTypeNameV2: type.mangledTypeName, mangledTypeNameByBundleIdentifierV2: {},
      title: localized(raw(property(type, 'title'))), ...(description ? { descriptionMetadata: { descriptionText: localized(raw(description)), searchKeywords: [] } } : {}),
      assistantDefinedSchemaTraits: [], assistantDefinedSchemas: [], authenticationPolicy: auth, isAuthPolExplicit: !!policy, isDiscoverable: discoverable,
      openAppWhenRun: opens, outputFlags: (widget ? 8 : 0) | (dialog ? 4 : 0), ...(returned ? { outputType: primitive(0) } : {}),
      parameters, presentationStyle: 0, supportedModes: opens ? 2 : continuable ? 8 : 1,
      systemProtocols: system, systemProtocolMetadata: systemMetadata, systemProtocolMetadataV2: systemMetadata };
    if (open) {
      const entity = entities[parameters[0]?.valueType?.entity?.wrapper?.typeName];
      if (!entity || parameters.length !== 1 || parameters[0].name !== 'target') fail(`unsupported OpenIntent ${type.typeName}`);
      actions[simple(type)].typeSpecificMetadata = ['LNActionTypeMetadataKeyEntityType', { string: { wrapper: entity.typeName } },
        'LNActionTypeMetadataKeyEntityMetadata', { entityMetadata: { wrapper: entity } }];
    }
  }
  const providers = types.filter(type => conforms(type, 'AppShortcutsProvider'));
  if (providers.length > 1) fail('more than one shortcuts provider');
  if (providers.length) {
    const builder = property(providers[0], 'appShortcuts');
    if (builder?.valueKind !== 'Builder' || builder.value?.type !== 'AppIntents.AppShortcutsBuilder') fail('missing shortcuts builder');
    for (const member of builder.value.members) {
      const value = member.element;
      if (member.kind !== 'buildExpression' || value?.valueKind !== 'InitCall' || value.value?.type !== 'AppIntents.AppShortcut') fail('unsupported shortcut expression');
      const intent = argument(value, 'intent')?.type?.slice(prefix.length), phrases = argument(value, 'phrases');
      if (!actions[intent] || phrases?.valueKind !== 'Array') fail('invalid shortcut intent or phrases');
      autoShortcuts.push({ actionIdentifier: intent, availabilityAnnotations: availability(providers[0]), phraseTemplates: phrases.value.map(p => shortcutPhrase(p, actions[intent])),
        shortTitle: localized(raw(argument(value, 'shortTitle'))), systemImageName: raw(argument(value, 'systemImageName')) });
    }
  }
  return { actions, assistantEntities: [], assistantIntentNegativePhrases: [], assistantIntents: [],
    ...(providers.length ? { autoShortcutProviderMangledName: providers[0].mangledTypeName } : {}), autoShortcuts, entities,
    enums: Object.values(enums).map(({ rawValues, ...e }) => e),
    generator: { name: 'exact', version: '1' }, negativePhrases: [], queries, shortcutTileColor: 14, version: 1 };
}
