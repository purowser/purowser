// What the assistant's panel takes from pi: the agent loop, the model layer, and the pieces a provider
// is built from. Bundled for the page by `cargo xtask assistant-pi` into `src/assistant/pi.js`; the panel's own code
// (`panel.js`) is the browser's and is not in here.
//
// pi's sign-in flows are not taken (they need Node): the browser signs in and gives the page a stand-in.
import { Agent } from "@earendil-works/pi-agent-core";
import {
  clampThinkingLevel,
  createModels,
  createProvider,
  fauxAssistantMessage,
  fauxProvider,
  fauxText,
  fauxThinking,
  fauxToolCall,
  getSupportedThinkingLevels,
} from "@earendil-works/pi-ai";
import { anthropicMessagesApi } from "@earendil-works/pi-ai/api/anthropic-messages.lazy";
import { googleGenerativeAIApi } from "@earendil-works/pi-ai/api/google-generative-ai.lazy";
import { openAICodexResponsesApi } from "@earendil-works/pi-ai/api/openai-codex-responses.lazy";
import { openAICompletionsApi } from "@earendil-works/pi-ai/api/openai-completions.lazy";
import { openAIResponsesApi } from "@earendil-works/pi-ai/api/openai-responses.lazy";
import { ANTHROPIC_MODELS } from "@earendil-works/pi-ai/providers/anthropic.models";
import { GOOGLE_MODELS } from "@earendil-works/pi-ai/providers/google.models";
import { OPENAI_MODELS } from "@earendil-works/pi-ai/providers/openai.models";
import { OPENAI_CODEX_MODELS } from "@earendil-works/pi-ai/providers/openai-codex.models";
import { OPENROUTER_MODELS } from "@earendil-works/pi-ai/providers/openrouter.models";
// Code mode: model-written JavaScript in a QuickJS VM (wasm, served by the browser) whose only capability is
// calling the tools it is given. The inline sandbox runs on the page's own thread: a page has no worker threads of its
// own scheme to give it.
import { InlineCodemodeSandbox } from "@earendil-works/pi-codemode/portable";

// How requests are made, by the name a model says it is asked with.
const apis = {
  "anthropic-messages": anthropicMessagesApi,
  "google-generative-ai": googleGenerativeAIApi,
  "openai-codex-responses": openAICodexResponsesApi,
  "openai-completions": openAICompletionsApi,
  "openai-responses": openAIResponsesApi,
};

globalThis.pwPi = {
  Agent,
  createModels,
  createProvider,
  levelsOf: getSupportedThinkingLevels,
  nearestLevel: clampThinkingLevel,
  // The providers Paw can talk to, by the browser's name for them (`model.rs`): pi's own name, the ways it is asked, and
  // the models pi knows of it. The panel builds the provider from these with the browser's stand-in.
  providers: {
    chatgpt: { id: "openai-codex", apis: ["openai-codex-responses"], models: OPENAI_CODEX_MODELS },
    openai: { id: "openai", apis: ["openai-responses"], models: OPENAI_MODELS },
    anthropic: { id: "anthropic", apis: ["anthropic-messages"], models: ANTHROPIC_MODELS },
    google: { id: "google", apis: ["google-generative-ai"], models: GOOGLE_MODELS },
    openrouter: { id: "openrouter", apis: ["openai-completions", "anthropic-messages"], models: OPENROUTER_MODELS },
  },
  api: (names) => Object.fromEntries(names.map((name) => [name, apis[name]()])),
  codemode: { InlineCodemodeSandbox },
  // The scripted provider, for the build's own check and the browser's tests. A page uses it only when the browser
  // hands it a script, which only a test build does.
  scripted: { provider: fauxProvider, message: fauxAssistantMessage, text: fauxText, thinking: fauxThinking, toolCall: fauxToolCall },
};
