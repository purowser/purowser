// Which models the panel offers, and how it asks them.
// - Which there are is the provider's word: the browser asked it (`catalog.rs`; the page has no credential to ask with)
//   and hands the list over. Without one yet, pi's own list.
// - How to talk to one is pi's word, for those pi knows. A model newer than this build's pi runs on what its provider
//   says of it, at the providers where that was tried with real ones; the others' new models wait for a build.
globalThis.pwModels = (() => {
  const LEVELS = ['off', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max'];

  // A model pi doesn't know, from its provider's words.
  const newer = {
    chatgpt: (m) => ({ api: 'openai-codex-responses', name: m.name.replace(/^(GPT-[\d.]+)-/, '$1 '), maxTokens: 128000 }),
    openrouter: (m) => ({ api: 'openai-completions', name: m.name, maxTokens: m.output || Math.min(m.context || 32000, 32000) }),
  };
  const describe = (provider, own, m) => {
    const levels = m.levels || [];
    const [input, output, cacheRead, cacheWrite] = m.price || [0, 0, 0, 0];
    return {
      type: 'chat',
      id: m.id,
      provider: own.id,
      reasoning: levels.some((l) => l !== 'off'),
      thinkingLevelMap: Object.fromEntries(LEVELS.map((l) => [l, !levels.includes(l) ? null : l === 'off' ? 'none' : l])),
      input: m.images ? ['text', 'image'] : ['text'],
      cost: { input, output, cacheRead, cacheWrite },
      contextWindow: m.context || 128000,
      ...newer[provider](m),
    };
  };

  // The models of `provider`, by id, in the order to offer them. `own`: pi's side of it (`pi.providers`); `listed`: what
  // the provider itself listed, if it was asked.
  const of = (provider, own, listed) => {
    // Only those that talk in a way the browser sends on.
    const known = new Map(Object.values(own.models).filter((m) => own.apis.includes(m.api)).map((m) => [m.id, m]));
    const byName = (all) => all.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }));
    const all = (listed || [])
      .map((m) => known.get(m.id) || (newer[provider] ? describe(provider, own, m) : null))
      .filter(Boolean);
    // Hundreds of them are found by name; a handful stands in the provider's own order, the newest first.
    const shown = !all.length ? byName([...known.values()]) : all.length > 60 ? byName(all) : all;
    return Object.fromEntries(shown.map((m) => [m.id, m]));
  };

  // How hard a model can be asked to think, by pi's rule. Where minimal is asked as low (Claude's own efforts begin
  // there), low says it.
  const levels = (pi, m) => {
    const map = m.thinkingLevelMap || {};
    const low = map.low || 'low';
    const least = map.minimal || (m.compat && m.compat.forceAdaptiveThinking ? low : 'minimal');
    return pi.levelsOf(m).filter((l) => l !== 'minimal' || least !== low);
  };
  // The effort asked of a model when the user chose `wanted`: that, or the nearest it has.
  const effort = (pi, m, wanted) => {
    const has = levels(pi, m);
    if (has.includes(wanted)) return wanted;
    const near = pi.nearestLevel(m, wanted);
    return has.includes(near) ? near : has.includes('low') ? 'low' : has[0] || 'off';
  };

  // What a request to a model asks for beside pi's own options.
  const options = (provider, m, wanted) => {
    // A page can't open the socket pi would rather use here (it can't set the headers): a streamed answer instead.
    if (provider === 'chatgpt') return { transport: 'sse' };
    // These two go by the longest answer a request allows, before there is one: OpenRouter refuses what could cost more
    // than the credit left, OpenAI counts it towards the rate limit. Not the model's whole length, then, but plenty for
    // an answer and the thinking before it. Where a model thinks longest, it may need it all.
    if (['openai', 'openrouter'].includes(provider) && !['xhigh', 'max'].includes(wanted)) return { maxTokens: Math.min(m.maxTokens, 32000) };
    return {};
  };

  return { of, levels, effort, options };
})();
