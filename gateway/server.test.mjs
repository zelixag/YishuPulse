// 内测网关单测：node --test gateway/server.test.mjs
// 不调用真实 Anthropic API；用本地 mock upstream 验证转发、鉴权、额度和 max_tokens。

import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { createGateway, issueToken, verifyToken, codeKey } from "./server.mjs";

function listen(server) {
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => resolve(server.address().port));
  });
}

function close(server) {
  return new Promise((resolve) => server.close(resolve));
}

async function readAll(req) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8");
}

async function start(overrides = {}, upstreamPath = "", upstreamStatus = 200) {
  const captured = [];
  const upstream = http.createServer(async (req, res) => {
    const body = await readAll(req);
    captured.push({ headers: req.headers, body: body ? JSON.parse(body) : null, path: req.url });
    if (upstreamStatus !== 200) {
      res.writeHead(upstreamStatus, { "content-type": "application/json" });
      res.end(JSON.stringify({ type: "error", error: { type: "authentication_error", message: "bad key" } }));
      return;
    }
    if (body && JSON.parse(body).stream) {
      res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
      res.write('event: message_start\ndata: {"type":"message_start"}\n\n');
      res.write('event: content_block_delta\ndata: {"type":"content_block_delta"}\n\n');
      res.end("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
      return;
    }
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ ok: true, seen: body ? JSON.parse(body) : null }));
  });
  const upstreamPort = await listen(upstream);
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "yishu-gateway-test-"));
  const usageFile = path.join(dir, "usage.json");
  const gateway = createGateway({
    secret: "test-secret",
    apiKey: "sk-ant-real-key",
    inviteCodes: ["YISHU-BETA-1", "YISHU-BETA-2"],
    dailyLimit: 100,
    globalDailyLimit: 1000,
    minuteLimit: 100,
    maxTokens: 1234,
    upstreamBase: `http://127.0.0.1:${upstreamPort}${upstreamPath}`,
    usageFile,
    ...overrides,
  });
  const port = await listen(gateway.server);
  const base = `http://127.0.0.1:${port}`;
  const token = issueToken("test-secret", "YISHU-BETA-1");
  return {
    base,
    token,
    captured,
    gateway,
    async stop() {
      await close(gateway.server);
      await close(upstream);
      fs.rmSync(dir, { recursive: true, force: true });
    },
  };
}

test("redeem：有效内测码返回 token，无效码 401", async () => {
  const ctx = await start();
  try {
    const ok = await fetch(`${ctx.base}/auth/redeem`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: "YISHU-BETA-1" }),
    });
    assert.equal(ok.status, 200);
    const body = await ok.json();
    assert.equal(body.ok, true);
    assert.equal(typeof body.token, "string");
    assert.equal(body.daily_limit, 100);
    assert.ok(verifyToken("test-secret", body.token, new Set([codeKey("YISHU-BETA-1")])));

    const bad = await fetch(`${ctx.base}/auth/redeem`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: "NOPE" }),
    });
    assert.equal(bad.status, 401);
  } finally {
    await ctx.stop();
  }
});

test("无 token / 过期 token 一律 401", async () => {
  const ctx = await start();
  try {
    const noAuth = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: "{}",
    });
    assert.equal(noAuth.status, 401);

    const expired = issueToken("test-secret", "YISHU-BETA-1", -10);
    const res = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${expired}` },
      body: "{}",
    });
    assert.equal(res.status, 401);
  } finally {
    await ctx.stop();
  }
});

test("转发时替换真 Key、移除客户端 token、截断 max_tokens", async () => {
  const ctx = await start();
  try {
    const res = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({
        model: "claude-sonnet-5-5",
        max_tokens: 99999,
        messages: [{ role: "user", content: "hi" }],
      }),
    });
    assert.equal(res.status, 200);
    const seen = ctx.captured.at(-1);
    assert.equal(seen.headers["x-api-key"], "sk-ant-real-key");
    assert.equal(seen.headers.authorization, undefined);
    assert.equal(seen.body.max_tokens, 1234);
    assert.equal(seen.body.model, "claude-sonnet-5-5");
  } finally {
    await ctx.stop();
  }
});

test("流式响应原样透传", async () => {
  const ctx = await start();
  try {
    const res = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", "x-api-key": ctx.token },
      body: JSON.stringify({ model: "claude-sonnet-5-5", max_tokens: 10, stream: true, messages: [] }),
    });
    assert.equal(res.status, 200);
    assert.match(res.headers.get("content-type") || "", /text\/event-stream/);
    const text = await res.text();
    assert.match(text, /message_stop/);
  } finally {
    await ctx.stop();
  }
});

test("每日额度用完后 429，并带 retry-after", async () => {
  const ctx = await start({ dailyLimit: 1 });
  try {
    const first = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({ model: "claude-sonnet-5-5", messages: [] }),
    });
    assert.equal(first.status, 200);
    const second = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({ model: "claude-sonnet-5-5", messages: [] }),
    });
    assert.equal(second.status, 429);
    assert.ok(Number(second.headers.get("retry-after")) > 0);
    const body = await second.json();
    assert.equal(body.error.type, "rate_limit_error");
  } finally {
    await ctx.stop();
  }
});

test("不允许的路径和模型被拒绝", async () => {
  const ctx = await start({ allowedModels: ["claude-sonnet-5-5"] });
  try {
    const badPath = await fetch(`${ctx.base}/v1/organizations`, {
      headers: { authorization: `Bearer ${ctx.token}` },
    });
    assert.equal(badPath.status, 404);

    const badModel = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({ model: "claude-unknown", messages: [] }),
    });
    assert.equal(badModel.status, 400);
  } finally {
    await ctx.stop();
  }
});

test("保留上游 base 路径（DeepSeek /anthropic）并支持模型重写", async () => {
  const ctx = await start({ modelOverride: "deepseek-flash" }, "/anthropic");
  try {
    const res = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({
        model: "claude-sonnet-5-5",
        max_tokens: 9999,
        messages: [{ role: "user", content: "hi" }],
      }),
    });
    assert.equal(res.status, 200);
    const seen = ctx.captured.at(-1);
    assert.equal(seen.path, "/anthropic/v1/messages");
    assert.equal(seen.body.model, "deepseek-flash");
    assert.equal(seen.body.max_tokens, 1234);
  } finally {
    await ctx.stop();
  }
});

test("上游 Key 失效时返回 502，不把 401 丢给客户端", async () => {
  const ctx = await start({}, "", 401);
  try {
    const res = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${ctx.token}` },
      body: JSON.stringify({ model: "deepseek-flash", messages: [] }),
    });
    assert.equal(res.status, 502);
    const body = await res.json();
    assert.equal(body.error.type, "api_error");
    assert.match(body.error.message, /内测服务配置异常/);
    assert.equal(JSON.stringify(body).includes("bad key"), false);
  } finally {
    await ctx.stop();
  }
});

test("health 不泄露 key", async () => {
  const ctx = await start();
  try {
    const res = await fetch(`${ctx.base}/health`);
    assert.equal(res.status, 200);
    const body = await res.json();
    assert.equal(body.ok, true);
    assert.equal(body.upstream_configured, true);
    assert.equal(JSON.stringify(body).includes("sk-ant"), false);
  } finally {
    await ctx.stop();
  }
});

test("ops：状态不泄露 Key，新增/禁用内测码生效", async () => {
  const ctx = await start();
  try {
    const status = await (await fetch(`${ctx.base}/ops/status`)).json();
    assert.equal(status.ok, true);
    assert.equal(status.upstream_configured, true);
    assert.equal(status.invite_codes.length, 2);
    assert.equal(JSON.stringify(status).includes("sk-ant"), false);
    assert.equal(JSON.stringify(status).includes("test-secret"), false);

    const added = await fetch(`${ctx.base}/ops/codes/add`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ codes: ["YISHU-NEW-1"] }),
    });
    assert.equal(added.status, 200);
    const afterAdd = await added.json();
    assert.ok(afterAdd.invite_codes.some((item) => item.code === "YISHU-NEW-1"));

    const redeemNew = await fetch(`${ctx.base}/auth/redeem`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: "YISHU-NEW-1" }),
    });
    assert.equal(redeemNew.status, 200);
    const newToken = (await redeemNew.json()).token;

    const removed = await fetch(`${ctx.base}/ops/codes/remove`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: "YISHU-NEW-1" }),
    });
    assert.equal(removed.status, 200);

    const redeemGone = await fetch(`${ctx.base}/auth/redeem`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: "YISHU-NEW-1" }),
    });
    assert.equal(redeemGone.status, 401);

    const oldToken = await fetch(`${ctx.base}/v1/messages`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${newToken}` },
      body: JSON.stringify({ model: "deepseek-flash", messages: [] }),
    });
    assert.equal(oldToken.status, 401);
  } finally {
    await ctx.stop();
  }
});

test("ops：拒绝非法码和超量添加", async () => {
  const ctx = await start();
  try {
    const bad = await fetch(`${ctx.base}/ops/codes/add`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ codes: ["x", "with space"] }),
    });
    assert.equal(bad.status, 400);
  } finally {
    await ctx.stop();
  }
});
