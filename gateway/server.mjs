// YishuPulse 内测网关：Claude Code CLI → 本服务 → api.anthropic.com
//
// 真 API Key 只在本服务环境变量里；客户端持有可撤销的短期 token。
// 零第三方依赖，只用 Node 内置模块。设计见 docs/ai-engine.md。
//
// 本地调试：
//   ANTHROPIC_API_KEY=sk-ant-... YISHU_GATEWAY_SECRET=dev \
//   YISHU_INVITE_CODES=YISHU-BETA-1 node gateway/server.mjs
//
// 生产：systemd 读取 /etc/yishu-ai.env，Nginx 反代 /ai/ → 127.0.0.1:5180。

import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import https from "node:https";
import path from "node:path";
import { pathToFileURL } from "node:url";

const VERSION = "v1";
const MAX_BODY_BYTES = 2 * 1024 * 1024;
const MAX_REDEEM_BYTES = 4 * 1024;

function base64url(input) {
  return Buffer.from(input).toString("base64url");
}

function safeEqual(a, b) {
  const left = Buffer.from(String(a));
  const right = Buffer.from(String(b));
  if (left.length !== right.length) return false;
  return crypto.timingSafeEqual(left, right);
}

export function codeKey(code) {
  return crypto.createHash("sha256").update(code).digest("hex").slice(0, 12);
}

function signature(secret, exp, key) {
  return crypto
    .createHmac("sha256", secret)
    .update(`${VERSION}|${exp}|${key}`)
    .digest("base64url");
}

export function issueToken(secret, code, ttlSeconds = 30 * 24 * 3600, now = Date.now()) {
  const exp = Math.floor(now / 1000) + ttlSeconds;
  const key = codeKey(code);
  return `${VERSION}.${exp}.${key}.${signature(secret, exp, key)}`;
}

export function verifyToken(secret, token, validKeys, now = Date.now()) {
  if (typeof token !== "string") return null;
  const parts = token.split(".");
  if (parts.length !== 4 || parts[0] !== VERSION) return null;
  const exp = Number(parts[1]);
  const key = parts[2];
  if (!Number.isFinite(exp) || exp <= Math.floor(now / 1000)) return null;
  if (!validKeys.has(key)) return null;
  const expected = signature(secret, exp, key);
  if (!safeEqual(parts[3], expected)) return null;
  return { exp, key };
}

function todayUtc(now = Date.now()) {
  return new Date(now).toISOString().slice(0, 10);
}

function nextUtcMidnight(now = Date.now()) {
  const d = new Date(now);
  d.setUTCHours(24, 0, 0, 0);
  return Math.floor(d.getTime() / 1000);
}

function loadUsage(file) {
  try {
    const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
    if (parsed && parsed.date === todayUtc()) {
      return { date: parsed.date, total: Number(parsed.total) || 0, codes: parsed.codes || {} };
    }
  } catch {
    // 首次运行 / 文件损坏都从空计数开始
  }
  return { date: todayUtc(), total: 0, codes: {} };
}

function saveUsage(file, usage) {
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(usage));
    fs.renameSync(tmp, file);
  } catch (err) {
    console.error(`[usage] 保存失败: ${err.message}`);
  }
}

function json(res, status, payload, headers = {}) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    "content-type": "application/json; charset=utf-8",
    "content-length": Buffer.byteLength(body),
    ...headers,
  });
  res.end(body);
}

function apiError(res, status, type, message, headers = {}) {
  json(res, status, { type: "error", error: { type, message } }, headers);
}

async function readBody(req, limit) {
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > limit) {
      const err = new Error("body too large");
      err.statusCode = 413;
      throw err;
    }
    chunks.push(chunk);
  }
  return Buffer.concat(chunks);
}

function parseInviteCodes(raw) {
  return String(raw || "")
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);
}

const CODE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9_-]{5,63}$/;

function normalizeCodes(input) {
  const list = Array.isArray(input) ? input : [input];
  const out = [];
  const seen = new Set();
  for (const item of list) {
    const code = String(item || "").trim();
    if (!code || !CODE_PATTERN.test(code) || seen.has(code)) continue;
    seen.add(code);
    out.push(code);
  }
  return out;
}

function readCodesFile(file) {
  try {
    const parsed = JSON.parse(fs.readFileSync(file, "utf8"));
    if (!Array.isArray(parsed)) return null;
    return normalizeCodes(parsed);
  } catch {
    return null;
  }
}

function saveCodesFile(file, codes) {
  try {
    fs.mkdirSync(path.dirname(file), { recursive: true });
    const tmp = `${file}.tmp`;
    fs.writeFileSync(tmp, JSON.stringify(normalizeCodes(codes), null, 2));
    fs.renameSync(tmp, file);
  } catch (err) {
    console.error(`[ops] 保存内测码失败: ${err.message}`);
  }
}

export function configFromEnv(env = process.env) {
  const secret = env.YISHU_GATEWAY_SECRET || crypto.randomBytes(32).toString("hex");
  if (!env.YISHU_GATEWAY_SECRET) {
    console.warn("[gateway] 未设置 YISHU_GATEWAY_SECRET，已生成临时 secret；重启后 token 全部失效");
  }
  const codes = parseInviteCodes(env.YISHU_INVITE_CODES);
  return {
    host: env.HOST || "127.0.0.1",
    port: Number(env.PORT) || 5180,
    secret,
    apiKey: env.UPSTREAM_API_KEY || env.ANTHROPIC_API_KEY || "",
    inviteCodes: codes,
    tokenTtlSeconds: Number(env.TOKEN_TTL_SECONDS) || 30 * 24 * 3600,
    dailyLimit: Number(env.DAILY_REQUEST_LIMIT) || 200,
    globalDailyLimit: Number(env.GLOBAL_DAILY_LIMIT) || 2000,
    minuteLimit: Number(env.MINUTE_REQUEST_LIMIT) || 20,
    maxTokens: Number(env.MAX_TOKENS) || 4096,
    modelOverride: env.MODEL_OVERRIDE || "",
    allowedModels: String(env.ALLOWED_MODELS || "")
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean),
    upstreamBase: (env.UPSTREAM_BASE || "https://api.anthropic.com").replace(/\/+$/, ""),
    usageFile: env.USAGE_FILE || path.join(process.cwd(), "logs", "gateway-usage.json"),
    codesFile: env.INVITE_CODES_FILE || "",
    now: () => Date.now(),
  };
}

export function createGateway(overrides = {}) {
  const config = { ...configFromEnv(), ...overrides };
  if (!config.codesFile) {
    config.codesFile = path.join(path.dirname(config.usageFile), "invite-codes.json");
  }
  // 码文件是运营台的事实来源；不存在时用 env 种子，之后以文件为准。
  const fileCodes = readCodesFile(config.codesFile);
  if (fileCodes !== null) {
    config.inviteCodes = fileCodes;
  } else {
    config.inviteCodes = normalizeCodes(config.inviteCodes);
    saveCodesFile(config.codesFile, config.inviteCodes);
  }
  const validKeys = new Set(config.inviteCodes.map(codeKey));
  const usage = loadUsage(config.usageFile);
  const minute = new Map();

  function persistCodes() {
    saveCodesFile(config.codesFile, config.inviteCodes);
  }

  function persist() {
    saveUsage(config.usageFile, usage);
  }

  function resetDailyIfNeeded() {
    const today = todayUtc(config.now());
    if (usage.date !== today) {
      usage.date = today;
      usage.total = 0;
      usage.codes = {};
      persist();
    }
  }

  function minuteAllowed(key) {
    const now = config.now();
    const cutoff = now - 60_000;
    const timestamps = (minute.get(key) || []).filter((t) => t > cutoff);
    if (timestamps.length >= config.minuteLimit) {
      minute.set(key, timestamps);
      return false;
    }
    timestamps.push(now);
    minute.set(key, timestamps);
    return true;
  }

  function takeQuota(key) {
    resetDailyIfNeeded();
    const used = usage.codes[key] || 0;
    if (used >= config.dailyLimit) {
      return { ok: false, reason: "daily", reset: nextUtcMidnight(config.now()) };
    }
    if (usage.total >= config.globalDailyLimit) {
      return { ok: false, reason: "global", reset: nextUtcMidnight(config.now()) };
    }
    if (!minuteAllowed(key)) {
      return { ok: false, reason: "minute", reset: Math.floor(config.now() / 1000) + 60 };
    }
    usage.codes[key] = used + 1;
    usage.total += 1;
    persist();
    return { ok: true };
  }

  function extractToken(req) {
    const auth = req.headers.authorization || "";
    if (auth.toLowerCase().startsWith("bearer ")) return auth.slice(7).trim();
    const key = req.headers["x-api-key"];
    return typeof key === "string" ? key.trim() : "";
  }

  // ---------- 运营台（只暴露给 Nginx Basic Auth 保护的 /ai/ops/） ----------

  function statusPayload() {
    resetDailyIfNeeded();
    const usedFor = (code) => usage.codes[codeKey(code)] || 0;
    return {
      ok: true,
      date: usage.date,
      upstream_configured: Boolean(config.apiKey),
      model: config.modelOverride || null,
      max_tokens: config.maxTokens,
      daily_limit: config.dailyLimit,
      global_daily_limit: config.globalDailyLimit,
      total_used: usage.total,
      reset_at: nextUtcMidnight(config.now()),
      invite_codes: config.inviteCodes.map((code) => {
        const used = usedFor(code);
        return {
          code,
          used,
          remaining: Math.max(0, config.dailyLimit - used),
        };
      }),
    };
  }

  async function handleOps(req, res, parsed) {
    if (parsed.pathname === "/ops/status") {
      if (req.method !== "GET") return apiError(res, 405, "invalid_request_error", "只支持 GET");
      return json(res, 200, statusPayload());
    }

    if (parsed.pathname === "/ops/codes/add") {
      if (req.method !== "POST") return apiError(res, 405, "invalid_request_error", "只支持 POST");
      let body;
      try {
        body = await readBody(req, 8 * 1024);
      } catch (err) {
        return apiError(res, err.statusCode || 400, "invalid_request_error", "请求体过大");
      }
      let payload;
      try {
        payload = JSON.parse(body.toString("utf8") || "{}");
      } catch {
        return apiError(res, 400, "invalid_request_error", "请求格式不对");
      }
      const incoming = normalizeCodes(payload.codes ?? payload.code);
      if (incoming.length === 0) {
        return apiError(res, 400, "invalid_request_error", "没有有效的内测码");
      }
      const next = normalizeCodes([...config.inviteCodes, ...incoming]);
      if (next.length > 100) {
        return apiError(res, 400, "invalid_request_error", "最多 100 个内测码");
      }
      config.inviteCodes = next;
      for (const code of incoming) validKeys.add(codeKey(code));
      persistCodes();
      for (const code of incoming) console.log(`[ops] 新增内测码 key=${codeKey(code)}`);
      return json(res, 200, statusPayload());
    }

    if (parsed.pathname === "/ops/codes/remove") {
      if (req.method !== "POST") return apiError(res, 405, "invalid_request_error", "只支持 POST");
      let body;
      try {
        body = await readBody(req, 8 * 1024);
      } catch (err) {
        return apiError(res, err.statusCode || 400, "invalid_request_error", "请求体过大");
      }
      let code = "";
      try {
        code = String(JSON.parse(body.toString("utf8") || "{}").code || "").trim();
      } catch {
        return apiError(res, 400, "invalid_request_error", "请求格式不对");
      }
      if (!CODE_PATTERN.test(code)) {
        return apiError(res, 400, "invalid_request_error", "内测码格式不对");
      }
      config.inviteCodes = config.inviteCodes.filter((item) => item !== code);
      validKeys.delete(codeKey(code));
      persistCodes();
      console.log(`[ops] 禁用内测码 key=${codeKey(code)}`);
      return json(res, 200, statusPayload());
    }

    return apiError(res, 404, "not_found_error", "运营接口不存在");
  }

  async function handleRedeem(req, res) {
    if (req.method !== "POST") return apiError(res, 405, "invalid_request_error", "只支持 POST");
    let body;
    try {
      body = await readBody(req, MAX_REDEEM_BYTES);
    } catch (err) {
      return apiError(res, err.statusCode || 400, "invalid_request_error", "请求体过大");
    }
    let code = "";
    try {
      code = String(JSON.parse(body.toString("utf8") || "{}").code || "").trim();
    } catch {
      return apiError(res, 400, "invalid_request_error", "请求格式不对");
    }
    if (!code || !config.inviteCodes.includes(code)) {
      return apiError(res, 401, "authentication_error", "内测码无效");
    }
    const token = issueToken(config.secret, code, config.tokenTtlSeconds, config.now());
    console.log(`[redeem] key=${codeKey(code)}`);
    return json(res, 200, {
      ok: true,
      token,
      expires_at: Math.floor(config.now() / 1000) + config.tokenTtlSeconds,
      daily_limit: config.dailyLimit,
    });
  }

  async function handleProxy(req, res, parsed, auth) {
    if (!config.apiKey) {
      return apiError(res, 503, "api_error", "网关未配置上游 API Key");
    }
    const pathname = parsed.pathname;
    const allowed =
      pathname === "/v1/messages" ||
      pathname === "/v1/messages/count_tokens" ||
      pathname === "/v1/models" ||
      pathname.startsWith("/v1/models/");
    if (!allowed) {
      return apiError(res, 404, "not_found_error", "不支持的路径");
    }

    let bodyBuffer = null;
    if (req.method !== "GET" && req.method !== "HEAD") {
      try {
        bodyBuffer = await readBody(req, MAX_BODY_BYTES);
      } catch (err) {
        return apiError(res, err.statusCode || 400, "invalid_request_error", "请求体过大");
      }
      if (pathname === "/v1/messages") {
        let payload;
        try {
          payload = JSON.parse(bodyBuffer.toString("utf8") || "{}");
        } catch {
          return apiError(res, 400, "invalid_request_error", "请求 JSON 无法解析");
        }
        if (config.modelOverride) payload.model = config.modelOverride;
        if (config.allowedModels.length > 0 && payload.model && !config.allowedModels.includes(payload.model)) {
          return apiError(res, 400, "invalid_request_error", `内测暂不支持模型 ${payload.model}`);
        }
        if (typeof payload.max_tokens !== "number" || payload.max_tokens > config.maxTokens) {
          payload.max_tokens = config.maxTokens;
        }
        bodyBuffer = Buffer.from(JSON.stringify(payload));
      }
    }

    // 保留上游 base 的路径（如 DeepSeek 的 /anthropic）；不能用前导 / 的 URL 解析，
    // 否则 new URL('/v1/messages', 'https://api.deepseek.com/anthropic') 会丢掉 /anthropic。
    const base = config.upstreamBase.replace(/\/+$/, "");
    const targetPath = parsed.pathname.replace(/^\/+/, "");
    const target = new URL(targetPath + parsed.search, `${base}/`);
    const transport = target.protocol === "https:" ? https : http;
    const headers = { ...req.headers };
    delete headers.host;
    delete headers.authorization;
    delete headers["x-api-key"];
    delete headers.cookie;
    delete headers["content-length"];
    headers["x-api-key"] = config.apiKey;
    if (bodyBuffer) headers["content-length"] = String(bodyBuffer.length);

    const started = config.now();
    const upstream = transport.request(
      target,
      { method: req.method, headers },
      (upstreamRes) => {
        // 上游 Key 失效时不要把 401 直接丢给客户端：那会让用户以为自己的内测码坏了。
        if (upstreamRes.statusCode === 401 || upstreamRes.statusCode === 403) {
          upstreamRes.resume();
          console.error(`[proxy] upstream auth failed status=${upstreamRes.statusCode}`);
          return apiError(res, 502, "api_error", "内测服务配置异常，请联系管理员");
        }
        const outHeaders = { ...upstreamRes.headers };
        delete outHeaders["transfer-encoding"];
        if ((outHeaders["content-type"] || "").includes("text/event-stream")) {
          outHeaders["cache-control"] = "no-cache";
          outHeaders["x-accel-buffering"] = "no";
        }
        res.writeHead(upstreamRes.statusCode || 502, outHeaders);
        upstreamRes.pipe(res);
        upstreamRes.on("end", () => {
          console.log(
            `[proxy] key=${auth.key} ${req.method} ${parsed.pathname} ${upstreamRes.statusCode} ${config.now() - started}ms`,
          );
        });
      },
    );

    upstream.on("error", (err) => {
      console.error(`[proxy] upstream error: ${err.message}`);
      if (!res.headersSent) {
        apiError(res, 502, "api_error", "网关上游暂时不可达");
      } else {
        res.end();
      }
    });
    req.on("aborted", () => upstream.destroy());
    if (bodyBuffer) upstream.end(bodyBuffer);
    else req.pipe(upstream);
  }

  const server = http.createServer(async (req, res) => {
    const parsed = new URL(req.url || "/", "http://localhost");

    if (parsed.pathname === "/health") {
      return json(res, 200, { ok: true, upstream_configured: Boolean(config.apiKey) });
    }
    if (parsed.pathname === "/auth/redeem") {
      try {
        return await handleRedeem(req, res);
      } catch (err) {
        console.error(`[redeem] ${err.message}`);
        return apiError(res, 500, "api_error", "网关内部错误");
      }
    }
    if (parsed.pathname === "/ops/status" || parsed.pathname.startsWith("/ops/codes/")) {
      try {
        return await handleOps(req, res, parsed);
      } catch (err) {
        console.error(`[ops] ${err.message}`);
        return apiError(res, 500, "api_error", "运营接口内部错误");
      }
    }
    if (parsed.pathname.startsWith("/v1/")) {
      const token = extractToken(req);
      const auth = verifyToken(config.secret, token, validKeys, config.now());
      if (!auth) {
        return apiError(res, 401, "authentication_error", "内测 token 无效或已过期，请重新输入内测码");
      }
      const quota = takeQuota(auth.key);
      if (!quota.ok) {
        const messages = {
          daily: "今日内测额度已用完，明天再来",
          global: "今日内测总额度已用完，明天再来",
          minute: "请求太频繁，歇一分钟再试",
        };
        return apiError(res, 429, "rate_limit_error", messages[quota.reason] || "额度不足", {
          "retry-after": String(Math.max(1, quota.reset - Math.floor(config.now() / 1000))),
          "x-should-retry": "false",
          "x-yishu-reset-at": String(quota.reset),
        });
      }
      try {
        return await handleProxy(req, res, parsed, auth);
      } catch (err) {
        console.error(`[proxy] ${err.message}`);
        if (!res.headersSent) return apiError(res, 500, "api_error", "网关内部错误");
        return res.end();
      }
    }
    return apiError(res, 404, "not_found_error", "路径不存在");
  });

  return { server, config, usage, issueToken, verifyToken };
}

function main() {
  const { server, config } = createGateway();
  server.listen(config.port, config.host, () => {
    console.log(`[gateway] listening on http://${config.host}:${config.port}`);
    console.log(
      `[gateway] invite codes=${config.inviteCodes.length} daily=${config.dailyLimit} max_tokens=${config.maxTokens} upstream=${config.upstreamBase}`,
    );
  });
  const stop = () => {
    console.log("[gateway] shutting down");
    server.close(() => process.exit(0));
    setTimeout(() => process.exit(1), 5000).unref();
  };
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main();
}
