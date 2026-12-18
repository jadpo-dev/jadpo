# Changelog

## 1.0.0

- first release

Fills the `ai` capability through Google's Gemini API: `ai.generate`
through `generateContent` with its structured output, `ai.stream` through
`streamGenerateContent` as server-sent events, and `ai.embed` through
`batchEmbedContents`, with each model's context window and price as
Google's pages gave them on 2026-12-01.
