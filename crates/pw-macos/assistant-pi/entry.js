// What the assistant's panel takes from pi: the agent loop, the model layer, and the pieces a provider
// is built from. Bundled for the page by `cargo xtask assistant-pi` into `src/assistant/pi.js`; the panel's own code
// (`panel.js`) is the browser's and is not in here.
//
// pi's sign-in flows are not taken (they need Node): the browser signs in and gives the page a stand-in.
import { Agent } from "@earendil-works/pi-agent-core";
import {
  createModels,
  createProvider,
  fauxAssistantMessage,
  fauxProvider,
  fauxText,
  fauxThinking,
  fauxToolCall,
} from "@earendil-works/pi-ai";
import { openAICodexResponsesApi } from "@earendil-works/pi-ai/api/openai-codex-responses.lazy";
import { OPENAI_CODEX_MODELS } from "@earendil-works/pi-ai/providers/openai-codex.models";
import { openAICompletionsApi } from "@earendil-works/pi-ai/api/openai-completions.lazy";
import { OPENROUTER_MODELS } from "@earendil-works/pi-ai/providers/openrouter.models";
// Code mode: model-written JavaScript in a QuickJS VM (wasm, served by the browser) whose only capability is
// calling the tools it is given. The inline sandbox runs on the page's own thread: a page has no worker threads of its
// own scheme to give it.
import { InlineCodemodeSandbox } from "@earendil-works/pi-codemode/portable";

globalThis.pwPi = {
  Agent,
  createModels,
  createProvider,
  // ChatGPT (Codex): pi's API and model list; the provider is built by the panel with the browser's stand-in.
  codex: { api: openAICodexResponsesApi, models: OPENAI_CODEX_MODELS },
  // OpenRouter with the user's key: the chat-completions API and pi's model list; the provider is built by the
  // panel with the browser's stand-in, like ChatGPT's.
  openrouter: { api: openAICompletionsApi, models: OPENROUTER_MODELS },
  codemode: { InlineCodemodeSandbox },
  // The scripted provider, for the build's own check and the browser's tests. A page uses it only when the browser
  // hands it a script, which only a test build does.
  scripted: { provider: fauxProvider, message: fauxAssistantMessage, text: fauxText, thinking: fauxThinking, toolCall: fauxToolCall },
};
