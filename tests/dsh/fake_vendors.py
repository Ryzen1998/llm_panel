#!/usr/bin/env python3
"""Test only: scripted stand-ins for Anthropic's Messages API, OpenAI's Responses API and
DeepSeek's chat completions, on one port of 127.0.0.1. They never contact anything. They refuse
what the companies' documentation says the real ones refuse (read 2026-12-22), and answer with
fake_llm.py's scripted steps in each one's own stream.

usage: fake_vendors.py PORT LOGFILE   (PORT 0: a free one, named in the line it prints; each request is a JSON line in LOGFILE; keys are logged by
their last four characters only)

  Anthropic   http://127.0.0.1:PORT            POST /v1/messages, GET /v1/models
  OpenAI      http://127.0.0.1:PORT/openai/v1  POST /responses, GET /models
  DeepSeek    http://127.0.0.1:PORT/deepseek   POST /chat/completions, GET /models

Keys: one that has "nocredit" in it has no money left, "limited" is rate limited, "busy" gets the
overloaded answer; "good" works; any other is a wrong key.
Words in the person's last message: "[[refused]]" ends an Anthropic reply with stop_reason refusal,
"[[drop]]" closes the connection halfway, "[[fail]]" answers 500; else as fake_llm.py.
Where a page doesn't give an error's exact words, the text here is this file's own.
"""
import base64, hashlib, json, os, re, sys, time
from http.server import ThreadingHTTPServer

PORT, LOGPATH = int(sys.argv[1]), sys.argv[2]
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.argv = [sys.argv[0], str(PORT), LOGPATH]
import fake_llm as base  # noqa: E402

EFFORTS = ("low", "medium", "high", "xhigh", "max")
# model: (thinking when the field is left out, accepts adaptive, disabled, budget, sampling free)
ADAPTIVE_ONLY = ("adaptive", True, False, False, False)
CLAUDE = {m: ADAPTIVE_ONLY for m in ("claude-opus-5-6", "claude-sonnet-5-6", "claude-fable-5-2", "claude-fable-5-1", "claude-fable-5", "claude-opus-5-5", "claude-sonnet-5-5")}
CLAUDE.update({
    "claude-haiku-5-5": ("adaptive", True, True, False, False), "claude-opus-5": ("adaptive", True, True, False, False),
    "claude-sonnet-5": ("adaptive", True, True, False, False),
    "claude-opus-4-8": ("off", True, True, False, False), "claude-opus-4-7": ("off", True, True, False, False),
    "claude-opus-4-6": ("off", True, True, True, True), "claude-sonnet-4-6": ("off", True, True, True, True),
    "claude-opus-4-5": ("off", False, True, True, True), "claude-haiku-4-5": ("off", False, True, True, True),
})
# a system message, and tools added or taken away, in mid-conversation (not Sonnet 5, nor 4.7 and before)
CLAUDE_CHANGES = {"claude-opus-5-6", "claude-sonnet-5-6", "claude-fable-5-2", "claude-fable-5-1", "claude-fable-5", "claude-opus-5-5", "claude-sonnet-5-5",
                  "claude-haiku-5-5", "claude-opus-5", "claude-opus-4-8"}
INLINE_TOOLS = "inline-tools-2026-09-15"
CLAUDE_FIELDS = {"model", "messages", "max_tokens", "system", "stream", "tools", "tool_choice", "thinking", "output_config", "metadata",
                 "temperature", "top_p", "top_k", "stop_sequences", "cache_control", "service_tier", "container", "inference_geo", "diagnostics", "speed"}
GPT_NO_OFF = ("gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-sol", "gpt-6-astra", "gpt-5", "gpt-5-mini", "o3")
GPT = {"gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-sol", "gpt-6.1-terra", "gpt-6-luna", "gpt-6-sol", "gpt-6-astra", "gpt-5.2", "gpt-5", "gpt-5-mini", "o3", "gpt-4.1"}
GPT_FIELDS = {"model", "input", "instructions", "max_output_tokens", "stream", "store", "include", "reasoning", "text", "tools", "tool_choice", "parallel_tool_calls",
              "prompt_cache_key", "prompt_cache_retention", "prompt_cache_options", "safety_identifier", "metadata", "service_tier", "temperature", "top_p", "truncation", "stream_options", "previous_response_id"}


ThreadingHTTPServer.request_queue_size = 256  # (5 resets a busy test)


class Refused(Exception):
    def __init__(self, status, kind, message, code=None, param=None):
        self.status, self.kind, self.message, self.code, self.param = status, kind, message, code, param


def sign(text, vendor):
    return vendor + ":" + base64.b64encode(hashlib.sha256((vendor + text).encode()).digest()).decode()


def need(ok, message, status=400, kind="invalid_request_error", code=None, param=None):
    if not ok:
        raise Refused(status, kind, message, code, param)


# ---------------------------------------------------------------- Anthropic
def check_claude(h, b):
    need(h.get("anthropic-version") in ("2023-06-01", "2026-10-21"), "anthropic-version: header is required")
    for k in b:
        need(k in CLAUDE_FIELDS, f"{k}: Extra inputs are not permitted")
    model = b.get("model")
    need(isinstance(model, str) and model, "model: Field required")
    if model not in CLAUDE:
        raise Refused(404, "not_found_error", f"model: {model}")
    default, adaptive, disabled, budget, free = CLAUDE[model]
    top = b.get("max_tokens")
    need(isinstance(top, int) and top >= 1, "max_tokens: Field required")
    need(top <= (64000 if model.endswith("4-5") else 128000), f"max_tokens: {top} is more than the model's maximum")
    t = b.get("thinking")
    kind = (t or {}).get("type")
    if kind == "adaptive":
        need(adaptive, "adaptive thinking is not supported on this model")
        need(t.get("display") in (None, "summarized", "omitted"), "thinking.display: not a value")
    elif kind == "enabled":
        need(budget, '"thinking.type.enabled" is not supported for this model. Use "thinking.type.adaptive" and "output_config.effort" to control thinking behavior.')
        need(isinstance(t.get("budget_tokens"), int) and 1024 <= t["budget_tokens"] < top, "thinking.budget_tokens: must be at least 1024 and less than max_tokens")
    elif kind == "disabled":
        need(disabled, '"thinking.type.disabled" is not supported for this model. Use "thinking.type.adaptive" and to minimize thinking, set "output_config.effort" to "low".')
    else:
        need(t is None, "thinking.type: not a value")
    on = kind in ("adaptive", "enabled") or (kind is None and default == "adaptive")
    effort = (b.get("output_config") or {}).get("effort")
    if effort is not None:
        need(effort in EFFORTS and not model == "claude-haiku-4-5", "output_config.effort: not supported")
        need(not (kind == "disabled" and effort in ("xhigh", "max")), f"output_config.effort '{effort}' is not supported when thinking is disabled on this model.")
    if free and not on:
        need(not ("temperature" in b and "top_p" in b), "`temperature` and `top_p` cannot both be specified for this model.")
    else:
        need(b.get("temperature", 1) == 1, "`temperature` may only be set to 1 for this model.")
        need("top_k" not in b and (0.95 <= b.get("top_p", 0.99) < 1 if free else b.get("top_p", 0.99) == 0.99), "`top_p` is not supported for this model.")
    marks = [0]

    def blocks(c):
        if isinstance(c, str):
            need(c.strip(), "text content blocks must be non-empty")
            return [{"type": "text", "text": c}]
        need(isinstance(c, list) and c, "content: must not be empty")
        for x in c:
            if x.get("cache_control"):
                marks[0] += 1
                need(x["type"] not in ("thinking", "redacted_thinking"), "cache_control: not on thinking blocks")
            if x["type"] == "text":
                need(x.get("text", "").strip(), "text content blocks must be non-empty")
            if x["type"] == "tool_result" and isinstance(x.get("content"), list):
                blocks(x["content"]) if x["content"] else None
        return c

    if isinstance(b.get("system"), list):
        blocks(b["system"])
    inline = INLINE_TOOLS in (h.get("anthropic-beta") or "")
    need(not inline or model in CLAUDE_CHANGES, f"{INLINE_TOOLS}: not supported on this model.")
    known = {}

    def tool_ok(tool):
        marks[0] += bool(tool.get("cache_control"))
        need(re.fullmatch(r"[a-zA-Z0-9_-]{1,128}", tool.get("name", "")), "tools.name: not a name")
        need(isinstance(tool.get("input_schema"), dict), "tools.input_schema: Field required")
        need(not tool.get("strict") or tool["input_schema"].get("additionalProperties") is False, "tools.strict: additionalProperties must be false")
    for tool in b.get("tools") or []:
        tool_ok(tool)
        known[tool["name"]] = not tool.get("defer_loading")
    need(not known or any(known.values()), "tools: at least one tool must not be deferred")
    msgs = b.get("messages")
    need(isinstance(msgs, list) and msgs, "messages: at least one message is required")
    need(msgs[-1]["role"] != "assistant", "This model does not support assistant message prefill. The conversation must end with a user message.")
    need(msgs[0]["role"] == "user", "messages: first message must use the \"user\" role")
    waiting, last_assistant = [], None
    for i, m in enumerate(msgs):
        need(m["role"] in ("user", "assistant", "system"), "messages.role: not a role")
        if m["role"] == "system":  # a note in mid-conversation, on the models that take them
            need(model in CLAUDE_CHANGES, f"messages.{i}.role: \"system\" is not supported on this model.")
            need(not waiting, f"messages.{i}: `tool_result` blocks must follow their `tool_use` immediately.")
            for x in blocks(m["content"]):
                need(x["type"] in ("text", "tool_addition", "tool_removal"), f"messages.{i}.content: {x['type']} is not allowed in a system message")
                if x["type"] == "text":
                    continue
                need(inline, f"messages.{i}.content: {x['type']} needs the {INLINE_TOOLS} beta")
                t = x["tool"]
                if x["type"] == "tool_addition":
                    need(t["type"] == "tool_definition", "tool_addition.tool: not a definition")
                    tool_ok(t["definition"])
                    known[t["definition"]["name"]] = True
                else:
                    need(t["type"] == "tool_reference" and known.get(t["name"]), f"tool_removal: no tool called {t['name']}")
                    known[t["name"]] = False
            continue
        c = blocks(m["content"])
        if m["role"] == "assistant":
            need(not waiting, f"messages.{i}: `tool_use` ids were found without `tool_result` blocks immediately after: {', '.join(waiting)}.")
            last_assistant = c
            for x in c:
                if x["type"] == "tool_use":
                    need(re.fullmatch(r"[a-zA-Z0-9_-]+", x["id"]), f"messages.{i}: tool_use.id: String should match pattern '^[a-zA-Z0-9_-]+$'")
                    need(isinstance(x.get("input"), dict), "tool_use.input: Input should be a valid dictionary")
                    waiting.append(x["id"])
                elif x["type"] == "thinking":
                    need(x.get("signature") == sign(x.get("thinking", ""), "anthropic"), f"messages.{i}.content: Invalid `signature` in `thinking` block")
        else:
            got = [x["tool_use_id"] for x in c if x["type"] == "tool_result"]
            for g in got:
                need(g in waiting, f"messages.{i}: unexpected `tool_use_id` found in `tool_result` blocks: {g}.")
            need(set(got) == set(waiting), f"messages.{i - 1}: `tool_use` ids were found without `tool_result` blocks immediately after: {', '.join(set(waiting) - set(got))}.")
            open_round, waiting = bool(got), []
            if i == len(msgs) - 1 and open_round and kind == "enabled":
                need(last_assistant[0]["type"] in ("thinking", "redacted_thinking"),
                     "Expected `thinking` or `redacted_thinking`, but found `tool_use`. When `thinking` is enabled, a final `assistant` message must start with a thinking block.")
    marks[0] += bool(b.get("cache_control"))
    need(marks[0] <= 4, f"A maximum of 4 blocks with cache_control may be provided. Found {marks[0]}.")
    return on, marks[0]


def from_claude(b):
    """The request in fake_llm's terms (OpenAI messages)."""
    s = b.get("system")
    out = [{"role": "system", "content": base.text_of(s)}] if s else []
    for m in b["messages"]:
        c = m["content"] if isinstance(m["content"], list) else [{"type": "text", "text": m["content"]}]
        for x in c:
            if x["type"] == "tool_result":
                out.append({"role": "tool", "tool_call_id": x["tool_use_id"], "content": base.text_of(x.get("content") or "")})
        if m["role"] == "assistant" or any(x["type"] == "text" for x in c):
            out.append({"role": m["role"], "content": "\n".join(x["text"] for x in c if x["type"] == "text")})
    tools = {t["name"]: None for t in b.get("tools") or [] if not t.get("defer_loading")}
    for m in b["messages"]:
        for x in m["content"] if m["role"] == "system" and isinstance(m["content"], list) else []:
            if x["type"] == "tool_addition":
                tools[x["tool"]["definition"]["name"]] = None
            elif x["type"] == "tool_removal":
                tools.pop(x["tool"]["name"], None)
    return {"messages": out, "tools": [{"function": {"name": t}} for t in tools]}


# ---------------------------------------------------------------- OpenAI
def check_gpt(h, b):
    for k in b:
        need(k in GPT_FIELDS, f"Unknown parameter: '{k}'.", code="unknown_parameter", param=k)
    model = b.get("model")
    if model not in GPT:
        raise Refused(404, "invalid_request_error", f"The model `{model}` does not exist or you do not have access to it.", "model_not_found", "model")
    reasons = model != "gpt-4.1"
    r = b.get("reasoning")
    if r is not None:
        need(reasons, "Unsupported parameter: 'reasoning.effort' is not supported with this model.", code="unsupported_parameter", param="reasoning.effort")
        e = r.get("effort")
        ok = ("low", "medium", "high") if model in ("gpt-5", "gpt-5-mini", "o3") else ("low", "medium", "high", "xhigh") if model == "gpt-5.2" else EFFORTS
        need(e is None or e in ok or (e == "none" and model not in GPT_NO_OFF), f"Unsupported value: '{e}' is not supported with the '{model}' model.", code="unsupported_value", param="reasoning.effort")
    if reasons:
        for k in ("temperature", "top_p"):
            need(k not in b, f"Unsupported parameter: '{k}' is not supported with this model.", code="unsupported_parameter", param=k)
    need(b.get("max_output_tokens") is None or b["max_output_tokens"] >= 16, "Invalid 'max_output_tokens': integer below minimum value. Expected a value >= 16.", code="integer_below_min_value", param="max_output_tokens")
    items = b.get("input")
    need(items, "Missing required parameter: 'input'.", param="input")
    if isinstance(items, str):
        return reasons, 0
    calls, answered = {}, set()
    for i, x in enumerate(items):
        t = x.get("type", "message")
        if x.get("id") is not None:
            want = {"message": "msg", "function_call": "fc", "reasoning": "rs", "custom_tool_call": "ctc"}.get(t)
            need(want is None or x["id"].startswith(want), f"Invalid 'input[{i}].id': '{x['id']}'. Expected an ID that begins with '{want}'.", code="invalid_value", param=f"input[{i}].id")
            need(len(x["id"]) <= 64, f"Invalid 'input[{i}].id': string too long.", param=f"input[{i}].id")
        if t == "message":
            need(x.get("role") in ("user", "assistant", "system", "developer"), "Invalid role.")
            for c in x["content"] if isinstance(x["content"], list) else []:
                allowed = ("output_text", "refusal") if x["role"] == "assistant" else ("input_text", "input_image", "input_file")
                need(c["type"] in allowed, f"Invalid value: '{c['type']}'. Supported values are: {allowed}.", code="invalid_value", param=f"input[{i}].content")
        elif t == "function_call":
            need(1 <= len(x["call_id"]) <= 64, f"Invalid 'input[{i}].call_id': string too long.", param=f"input[{i}].call_id")
            need(isinstance(x.get("arguments"), str), "arguments: must be a string")
            calls[x["call_id"]] = i
        elif t == "function_call_output":
            need(x["call_id"] in calls, f"No tool call found for function call output with call_id {x['call_id']}.", param="input")
            answered.add(x["call_id"])
        elif t == "reasoning":
            need(str(x.get("encrypted_content") or "").startswith("openai:"), "The encrypted content could not be verified. Reason: Encrypted content could not be decrypted or parsed.", code="invalid_encrypted_content")
            need(i + 1 < len(items) and items[i + 1].get("role") != "user", f"Item '{x.get('id')}' of type 'reasoning' was provided without its required following item.", param="input")
        elif t == "additional_tools":  # tools declared in the conversation (GPT-5.6 on)
            need(model.startswith("gpt-6") and isinstance(x.get("tools"), list), "additional_tools: not on this model")
        elif t == "configuration_update":  # the Think level changed in the conversation (GPT-6)
            e = (x.get("reasoning") or {}).get("effort")
            need(model.startswith("gpt-6") and (e in EFFORTS or (e == "none" and model not in GPT_NO_OFF)), f"Unsupported value: '{e}' is not supported with the '{model}' model.", code="unsupported_value")
        else:
            need(False, f"Invalid value: '{t}'.", code="invalid_value", param=f"input[{i}]")
    for c in calls:
        need(c in answered, f"No tool output found for function call {c}.", param="input")
    return reasons and (r or {}).get("effort") != "none", 0


def from_gpt(b):
    out = [{"role": "system", "content": b["instructions"]}] if b.get("instructions") else []
    items = b["input"] if isinstance(b["input"], list) else [{"role": "user", "content": b["input"]}]
    last = None
    for x in items:
        t = x.get("type", "message")
        if t == "message":
            role = "system" if x["role"] == "developer" else x["role"]
            if not (role == "assistant" and last == "assistant"):
                out.append({"role": role, "content": base.text_of(x["content"])})
            last = role
        elif t == "function_call":
            if last != "assistant":
                out.append({"role": "assistant", "content": ""})
            last = "assistant"
        elif t == "function_call_output":
            out.append({"role": "tool", "content": x["output"] if isinstance(x["output"], str) else base.text_of(x["output"])})
            last = "tool"
        elif t == "reasoning" and last == "assistant":
            last = "thought"
    tools = list(b.get("tools") or []) + [t for x in items if x.get("type") == "additional_tools" for t in x["tools"]]
    return {"messages": out, "tools": [{"function": {"name": t.get("name")}} for t in tools]}


# ---------------------------------------------------------------- DeepSeek
def check_deepseek(h, b):
    model = b.get("model")
    need(model in ("deepseek-flash", "deepseek-v4-pro"), f"Model Not Exist: {model}")
    need("max_completion_tokens" not in b, "max_completion_tokens: unknown field")
    need(b.get("max_tokens") is None or 1 <= b["max_tokens"] <= 393216, "Invalid max_tokens value, the valid range of max_tokens is [1, 393216]")
    need(not b.get("stream_options") or b.get("stream"), "stream_options should be set along with stream = true")
    effort = b.get("reasoning_effort")
    need(effort in (None, "none", "low", "high", "max", "minimal", "medium", "xhigh", "ultra"), "reasoning_effort: unknown value")
    t = (b.get("thinking") or {}).get("type")
    need(t in (None, "enabled", "disabled"), "thinking.type: unknown value")
    on = t == "enabled" or (t is None and effort != "none")
    waiting = []
    for m in b.get("messages") or []:
        need(m["role"] in ("system", "user", "assistant", "tool"), f"unknown role {m['role']}")
        if m["role"] == "tool":
            need(m.get("tool_call_id") in waiting, "Messages with role 'tool' must be a response to a preceding message with 'tool_calls'")
            waiting.remove(m["tool_call_id"])
            continue
        need(not waiting, "An assistant message with 'tool_calls' must be followed by tool messages responding to each 'tool_call_id'.")
        if m["role"] == "assistant":
            waiting = [c["id"] for c in m.get("tool_calls") or []]
            if on and b.get("tools"):
                need("reasoning_content" in m, "The `reasoning_content` in the thinking mode must be passed back to the API.")
        if isinstance(m.get("content"), list) and any(p["type"] == "image_url" for p in m["content"]):
            need(model == "deepseek-flash", "This model does not support image input.")
            need(m["role"] != "assistant", "Images aren't allowed in assistant messages.")
    need(not waiting, "An assistant message with 'tool_calls' must be followed by tool messages responding to each 'tool_call_id'.")
    return on, 0


VENDORS = {
    "anthropic": (check_claude, from_claude), "openai": (check_gpt, from_gpt), "deepseek": (check_deepseek, lambda b: b),
}


def pictures(body):
    return json.dumps(body).count('"image"') + json.dumps(body).count('"image_url"') // 2 + json.dumps(body).count('"input_image"')


class Handler(base.Handler):
    def who(self):
        p = self.path.split("?")[0]
        if p.startswith("/openai/v1/"):
            return "openai", p[len("/openai/v1"):]
        if p.startswith("/deepseek/"):
            return "deepseek", p[len("/deepseek"):]
        return "anthropic", p

    def key(self, vendor):
        if vendor == "anthropic":
            return self.headers.get("x-api-key") or ""
        return (self.headers.get("Authorization") or "").removeprefix("Bearer ")

    def refuse(self, vendor, e):
        base.LOG.write(json.dumps({"t": time.time(), "vendor": vendor, "refused": e.message, "status": e.status}) + "\n")
        print(f"fake-vendors: {vendor} refused {e.status}: {e.message}", flush=True)
        if vendor == "anthropic":
            self.send_json(e.status, {"type": "error", "error": {"type": e.kind, "message": e.message}, "request_id": "req_test"})
        else:
            self.send_json(e.status, {"error": {"message": e.message, "type": e.kind, "param": e.param, "code": e.code}})

    def admit(self, vendor):
        k = self.key(vendor)
        masked = f"{k[:3]}***{k[-4:]}"
        if "nocredit" in k:
            if vendor == "anthropic":
                raise Refused(400, "invalid_request_error", "Your credit balance is too low to access the Anthropic API. Please go to Plans & Billing to upgrade or purchase credits.")
            if vendor == "openai":
                raise Refused(429, "insufficient_quota", "You exceeded your current quota, please check your plan and billing details.", "credit_balance_exhausted")
            raise Refused(402, "unknown_error", "Insufficient Balance", "invalid_request_error")
        if "limited" in k:
            raise Refused(429, "rate_limit_error", "Too many requests.", "rate_limit_exceeded")
        if "busy" in k:
            raise Refused(529 if vendor == "anthropic" else 503, "overloaded_error", "Overloaded")
        if "good" not in k:
            if vendor == "anthropic":
                raise Refused(401, "authentication_error", "invalid x-api-key")
            raise Refused(401, "invalid_request_error", f"Incorrect API key provided: {masked}.", "invalid_api_key")

    def do_GET(self):
        vendor, path = self.who()
        base.LOG.write(json.dumps({"t": time.time(), "vendor": vendor, "method": "GET", "path": self.path}) + "\n")
        try:
            self.admit(vendor)
        except Refused as e:
            return self.refuse(vendor, e)
        if vendor == "anthropic" and path == "/v1/models":
            def info(i):
                d, a, dis, bud, _ = CLAUDE[i]
                yes = lambda v: {"supported": v}
                old = i.endswith("4-5")
                return {"type": "model", "id": i, "display_name": i.replace("claude-", "Claude ").replace("-", " ").title(), "created_at": "2026-01-01T00:00:00Z",
                        "max_input_tokens": 200000 if old else 1000000, "max_tokens": 64000 if old else 128000,
                        "capabilities": {"image_input": yes(True), "effort": {"supported": not old, **{e: yes(not old) for e in EFFORTS}},
                                         "thinking": {"supported": True, "types": {"adaptive": yes(a), "disabled": yes(dis), "enabled": yes(bud), "between_tools": yes(False)}}}}
            ids = list(CLAUDE) + ["claude-nova-6"]
            CLAUDE.setdefault("claude-nova-6", ADAPTIVE_ONLY)
            after = re.search(r"after_id=([\w.-]+)", self.path)
            at = ids.index(after.group(1)) + 1 if after else 0
            page = ids[at:at + 10]
            return self.send_json(200, {"data": [info(i) for i in page], "first_id": page[0], "last_id": page[-1], "has_more": at + 10 < len(ids)})
        if vendor == "openai" and path == "/models":
            ids = sorted(GPT) + ["text-embedding-3-large", "gpt-image-2", "whisper-1", "gpt-realtime-2", "tts-1", "gpt-7-nova"]
            return self.send_json(200, {"object": "list", "data": [{"id": i, "object": "model", "created": 1766000000 + n, "owned_by": "openai"} for n, i in enumerate(ids)]})
        if vendor == "deepseek" and path == "/models":
            m = lambda i, n, img: {"id": i, "object": "model", "owned_by": "deepseek", "name": n, "context_window": 1048576, "max_output_tokens": 393216,
                                   "input_modalities": ["text", "image"] if img else ["text"], "output_modalities": ["text"], "effort": {"supported_levels": ["low", "high", "max"], "default_level": "high"}}
            return self.send_json(200, {"object": "list", "data": [m("deepseek-flash", "DeepSeek-V4.1-Flash", True), m("deepseek-v4-pro", "DeepSeek-V4-Pro", False)]})
        self.send_json(404, {"error": {"message": "not found"}})

    def do_POST(self):
        vendor, path = self.who()
        raw = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        try:
            need(path == {"anthropic": "/v1/messages", "openai": "/responses", "deepseek": "/chat/completions"}[vendor], f"no such path {path}", 404, "not_found_error")
            self.admit(vendor)
            b = json.loads(raw)
            check, convert = VENDORS[vendor]
            on, marks = check(self.headers, b)
        except Refused as e:
            base.LOG.write(json.dumps({"t": time.time(), "vendor": vendor, "body_of_refused": json.loads(raw or b"{}")}) + "\n")
            return self.refuse(vendor, e)
        with base.lock:
            base.seq[0] += 1
            k = base.seq[0]
        asked = convert(b)
        steps, at = base.reply_for(asked)
        thinking, text, calls = steps[at]
        words = base.last_user(asked["messages"])[1]
        thinking = (thinking or "A short thought.") if on else ""
        base.LOG.write(json.dumps({"t": time.time(), "n": k, "vendor": vendor, "method": "POST", "path": self.path, "key": self.key(vendor)[-4:], "model": b["model"],
                                   "agent": self.headers.get("User-Agent"), "headers": sorted(self.headers.keys()), "beta": self.headers.get("anthropic-beta"), "offered": [t["function"]["name"] for t in asked.get("tools") or []], "cache_marks": marks, "pictures": pictures(b), "body": b,
                                   "messages": asked["messages"], "step": at, "reply": {"text": text, "calls": [c[0] for c in calls]}}) + "\n")
        print(f"fake-vendors: #{k} {vendor} {b['model']} tools={len(b.get('tools') or [])} step={at} -> {[c[0] for c in calls] or 'text'}", flush=True)
        if "[[fail]]" in words:
            return self.refuse(vendor, Refused(500, "api_error", "Internal server error"))
        size = len(raw) // 4
        out = 60 + 2 * len(text.split())
        ids = [f"{ {'anthropic': 'toolu_', 'openai': 'call_', 'deepseek': 'call_00_'}[vendor] }{k:04d}{j}" for j in range(len(calls))]
        if not b.get("stream"):
            return self.send_json(200, self.whole(vendor, b, k, thinking, text, calls, ids, size, out))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()

        def send(obj, event=None):
            data = ((f"event: {event}\n" if event else "") + "data: " + (obj if isinstance(obj, str) else json.dumps(obj)) + "\n\n").encode()
            self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data))
            self.wfile.flush()

        try:
            stream = {"anthropic": self.claude_stream, "openai": self.gpt_stream, "deepseek": self.deepseek_stream}[vendor]
            for n, ev in enumerate(stream(b, k, thinking, text, calls, ids, size, out, words)):
                if "[[drop]]" in words and n > 6:
                    self.close_connection = True
                    self.connection.close()
                    return
                send(ev, ev.get("type") if vendor != "deepseek" and isinstance(ev, dict) else None)
                time.sleep(0.01)
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError, OSError):
            pass

    def whole(self, vendor, b, k, thinking, text, calls, ids, size, out):
        if vendor == "anthropic":
            content = ([{"type": "thinking", "thinking": thinking, "signature": sign(thinking, vendor)}] if thinking else []) + ([{"type": "text", "text": text}] if text else [])
            content += [{"type": "tool_use", "id": i, "name": c[0], "input": c[1]} for i, c in zip(ids, calls)]
            return {"id": f"msg_{k}", "type": "message", "role": "assistant", "model": b["model"], "content": content, "stop_reason": "tool_use" if calls else "end_turn",
                    "stop_sequence": None, "usage": {"input_tokens": size, "output_tokens": out}}
        if vendor == "openai":
            return {"id": f"resp_{k}", "object": "response", "status": "completed", "model": b["model"], "output": self.gpt_items(k, thinking, text, calls, ids),
                    "usage": self.gpt_usage(size, out)}
        m = {"role": "assistant", "content": text}
        if thinking:
            m["reasoning_content"] = thinking
        if calls:
            m["tool_calls"] = [{"id": i, "type": "function", "function": {"name": c[0], "arguments": json.dumps(c[1])}} for i, c in zip(ids, calls)]
        return {"id": f"c{k}", "object": "chat.completion", "model": b["model"], "choices": [{"index": 0, "message": m, "finish_reason": "tool_calls" if calls else "stop"}],
                "usage": {"prompt_tokens": size, "completion_tokens": out, "total_tokens": size + out}}

    def claude_stream(self, b, k, thinking, text, calls, ids, size, out, words):
        cached = size // 2 if b.get("cache_control") or json.dumps(b).count("cache_control") else 0
        yield {"type": "message_start", "message": {"id": f"msg_{k}", "type": "message", "role": "assistant", "model": b["model"], "content": [], "stop_reason": None, "stop_sequence": None,
                                                    "usage": {"input_tokens": size - cached, "cache_creation_input_tokens": 0, "cache_read_input_tokens": cached, "output_tokens": 1}}}
        n = 0
        if thinking:
            shown = (b.get("thinking") or {}).get("display") == "summarized" or b["model"].endswith(("4-5", "4-6"))
            said = thinking if shown else ""
            yield {"type": "content_block_start", "index": n, "content_block": {"type": "thinking", "thinking": "", "signature": ""}}
            for w in (said.split(" ") if said else [""]):
                yield {"type": "content_block_delta", "index": n, "delta": {"type": "thinking_delta", "thinking": w + " " if w else ""}}
            yield {"type": "content_block_delta", "index": n, "delta": {"type": "signature_delta", "signature": sign("".join(w + " " for w in said.split(" ")) if said else "", "anthropic")}}
            yield {"type": "content_block_stop", "index": n}
            n += 1
        yield {"type": "ping"}
        if text:
            yield {"type": "content_block_start", "index": n, "content_block": {"type": "text", "text": ""}}
            for w in text.split(" "):
                yield {"type": "content_block_delta", "index": n, "delta": {"type": "text_delta", "text": w + " "}}
            yield {"type": "content_block_stop", "index": n}
            n += 1
        for i, c in zip(ids, calls):
            yield {"type": "content_block_start", "index": n, "content_block": {"type": "tool_use", "id": i, "name": c[0], "input": {}}}
            a = json.dumps(c[1])
            for p in range(0, len(a), 40):
                yield {"type": "content_block_delta", "index": n, "delta": {"type": "input_json_delta", "partial_json": a[p:p + 40]}}
            yield {"type": "content_block_stop", "index": n}
            n += 1
        why = "refusal" if "[[refused]]" in words else "tool_use" if calls else "end_turn"
        yield {"type": "message_delta", "delta": {"stop_reason": why, "stop_sequence": None}, "usage": {"output_tokens": out}}
        yield {"type": "message_stop"}

    def gpt_usage(self, size, out):
        return {"input_tokens": size, "input_tokens_details": {"cached_tokens": size // 2}, "output_tokens": out, "output_tokens_details": {"reasoning_tokens": 20}, "total_tokens": size + out}

    def gpt_items(self, k, thinking, text, calls, ids):
        items = []
        if thinking:
            items.append({"type": "reasoning", "id": f"rs_{k}", "summary": [{"type": "summary_text", "text": thinking}], "encrypted_content": sign(thinking, "openai")})
        if text:
            items.append({"type": "message", "id": f"msg_{k}", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": text, "annotations": []}]})
        for i, c in zip(ids, calls):
            items.append({"type": "function_call", "id": "fc_" + i[5:], "call_id": i, "name": c[0], "arguments": json.dumps(c[1]), "status": "completed"})
        return items

    def gpt_stream(self, b, k, thinking, text, calls, ids, size, out, words):
        seq = iter(range(100000))
        ev = lambda t, **kw: {"type": t, "sequence_number": next(seq), **kw}
        head = {"id": f"resp_{k}", "object": "response", "status": "in_progress", "model": b["model"], "output": []}
        yield ev("response.created", response=head)
        yield ev("response.in_progress", response=head)
        summary = (b.get("reasoning") or {}).get("summary")
        items = self.gpt_items(k, thinking if summary else "", text, calls, ids)
        for n, it in enumerate(items):
            if it["type"] == "reasoning":
                yield ev("response.output_item.added", output_index=n, item={**it, "summary": [], "encrypted_content": None})
                yield ev("response.reasoning_summary_part.added", item_id=it["id"], output_index=n, summary_index=0, part={"type": "summary_text", "text": ""})
                for w in thinking.split(" "):
                    yield ev("response.reasoning_summary_text.delta", item_id=it["id"], output_index=n, summary_index=0, delta=w + " ")
                yield ev("response.reasoning_summary_text.done", item_id=it["id"], output_index=n, summary_index=0, text=thinking)
                yield ev("response.reasoning_summary_part.done", item_id=it["id"], output_index=n, summary_index=0, part=it["summary"][0])
            elif it["type"] == "message":
                yield ev("response.output_item.added", output_index=n, item={**it, "content": [], "status": "in_progress"})
                yield ev("response.content_part.added", item_id=it["id"], output_index=n, content_index=0, part={"type": "output_text", "text": "", "annotations": []})
                for w in text.split(" "):
                    yield ev("response.output_text.delta", item_id=it["id"], output_index=n, content_index=0, delta=w + " ")
                yield ev("response.output_text.done", item_id=it["id"], output_index=n, content_index=0, text=text)
                yield ev("response.content_part.done", item_id=it["id"], output_index=n, content_index=0, part=it["content"][0])
            else:
                yield ev("response.output_item.added", output_index=n, item={**it, "arguments": "", "status": "in_progress"})
                a = it["arguments"]
                for p in range(0, len(a), 40):
                    yield ev("response.function_call_arguments.delta", item_id=it["id"], output_index=n, delta=a[p:p + 40])
                yield ev("response.function_call_arguments.done", item_id=it["id"], output_index=n, arguments=a)
            yield ev("response.output_item.done", output_index=n, item=it)
        yield ev("response.completed", response={**head, "status": "completed", "output": items, "usage": self.gpt_usage(size, out)})

    def deepseek_stream(self, b, k, thinking, text, calls, ids, size, out, words):
        def chunk(delta, finish=None, usage=None):
            return {"id": f"c{k}", "object": "chat.completion.chunk", "created": 1766000000, "model": b["model"], "choices": [{"index": 0, "delta": delta, "finish_reason": finish}], "usage": usage}
        yield chunk({"role": "assistant", "content": "", "reasoning_content": None})
        for w in thinking.split(" ") if thinking else []:
            yield chunk({"content": None, "reasoning_content": w + " "})
        for w in text.split(" ") if text else []:
            yield chunk({"content": w + " ", "reasoning_content": None})
        for j, (i, c) in enumerate(zip(ids, calls)):
            a = json.dumps(c[1])
            yield chunk({"tool_calls": [{"index": j, "id": i, "type": "function", "function": {"name": c[0], "arguments": ""}}]})
            for p in range(0, len(a), 40):
                yield chunk({"tool_calls": [{"index": j, "function": {"arguments": a[p:p + 40]}}]})
        yield chunk({"content": ""}, "tool_calls" if calls else "stop",
                    {"prompt_tokens": size, "completion_tokens": out, "total_tokens": size + out, "prompt_cache_hit_tokens": size // 2, "prompt_cache_miss_tokens": size - size // 2,
                     "completion_tokens_details": {"reasoning_tokens": 20}})
        yield "[DONE]"


if __name__ == "__main__":
    srv = ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    # (port 0: the system's pick, told here)
    print(f"fake-vendors: listening on 127.0.0.1:{srv.server_port}", flush=True)
    srv.serve_forever()
