// Minimal stand-ins for `cloudflare:workers` so the Worker logic can be
// exercised in plain Node without Wrangler, Miniflare or Docker.
export class DurableObject {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
  }
}

export class WorkerEntrypoint {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
  }
}
