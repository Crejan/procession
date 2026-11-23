---
id: agent-tools-carry-flat-positional-parameters
title: Agent tools carry flat positional parameters, and an adapter action is offered only when it fits that form
date: 2026-11-19
status: proposed
---
# Agent tools carry flat positional parameters, and an adapter action is offered only when it fits that form

## Context

The stage-1 call form is frozen: its parameters are a list of strings, at
most 512 bytes each. place's tools take named arguments (SPEC 6.1), and
an adapter action declares a JSON Schema object whose member order is not
an order anyone may rely on. A purpose of 200 characters can be 800 bytes
in UTF-8. The shared layer joins an action's words with `_` and keeps `-`.

## Decision

- A call's parameters are a list of strings, `resource` first.
- An adapter action is offered to agents only if its adapter lists the
  parameter names in order (`params_order` in `describe`), every parameter
  flattens to a string (text, enum, number, bool, timestamp), and none is
  nested or an array. Otherwise the action is not offered, and place logs
  it.
- A tool is named `place_<capability>_<action>` with spaces joined by `_`
  only, so a `-` stays. An action whose words are not valid action words,
  or whose tool name collides with another's, is not offered.
- Over MCP a purpose is 200 characters or 512 bytes, whichever is less;
  other entrances keep 200 characters.

## Consequences

- Some adapter actions reach people through the web UI and never reach
  agents.
- An adapter author writes `params_order` to make an action available to
  agents.
- The parameter order is told to the model in the tool description and in
  the instructions until per-position descriptions exist.
