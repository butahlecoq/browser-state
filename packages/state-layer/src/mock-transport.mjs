// In-memory transport for tests and the worked example. It implements the same
// five operations the replay engine needs, so the engine is exercised without
// a browser. The real browse adapter maps `call` to the relay and the rest to
// its observation/action primitives.

import { normalizeObservation } from "./observation.mjs";

const PAGE = "https://mock.test";
const VALID_USER = "tomsmith";
const VALID_PASSWORD = "SuperSecretPassword!";

export function createMockTransport(options = {}) {
  const {
    startRoute = "login",
    clock = () => "2026-12-12",
    unknownOn = null,
  } = options;

  let route = startRoute;
  let epoch = 1;
  let seq = 0;
  let username = "";
  let password = "";
  let flash = "";
  let dateValue = clock();
  const deleted = new Set();

  const url = () => `${PAGE}/${route}`;

  function pageText() {
    const parts = [flash, "Secure Area", "Editor"];
    return parts.filter(Boolean).join("\n");
  }

  function entities() {
    if (route === "login") {
      return [
        {
          id: "username",
          role: "textbox",
          name: "Username",
          kind: "textbox",
          label: "Username",
          region: [{ role: "main" }, { role: "form", name: "Login" }],
          value: username,
          actions: ["fill"],
        },
        {
          id: "password",
          role: "textbox",
          name: "Password",
          kind: "textbox",
          label: "Password",
          region: [{ role: "main" }, { role: "form", name: "Login" }],
          value: password,
          actions: ["fill"],
        },
        {
          id: "login",
          role: "button",
          name: "Login",
          kind: "button",
          region: [{ role: "main" }, { role: "form", name: "Login" }],
          actions: ["click"],
        },
      ];
    }
    if (route === "secure") {
      return [
        {
          id: "secure-heading",
          role: "heading",
          name: "Secure Area",
          kind: "heading",
          region: [{ role: "main" }],
          text: "Secure Area",
        },
        {
          id: "report-date",
          role: "textbox",
          name: "Report date",
          kind: "textbox",
          label: "Report date",
          region: [{ role: "main" }, { role: "form", name: "Report" }],
          value: dateValue,
          actions: ["fill"],
        },
        {
          id: "logout",
          role: "button",
          name: "Logout",
          kind: "button",
          region: [{ role: "main" }],
          actions: ["click"],
        },
      ];
    }
    if (route === "list") {
      const rows = [];
      for (const [id, row] of [
        ["row1-delete", "Row 1"],
        ["row2-delete", "Row 2"],
      ]) {
        if (!deleted.has(id)) {
          rows.push({
            id,
            role: "button",
            name: "Delete",
            kind: "button",
            region: [{ role: "main" }, { role: "list" }, { role: "row", name: row }],
            actions: ["click"],
          });
        }
      }
      rows.push({
        id: "save",
        role: "button",
        name: "Save",
        kind: "button",
        region: [{ role: "main" }, { role: "form", name: "Editor" }],
        actions: ["click"],
      });
      return rows;
    }
    if (route === "renamed") {
      return [
        {
          id: "submit",
          role: "button",
          name: "Submit",
          kind: "button",
          region: [{ role: "main" }, { role: "form", name: "Editor" }],
          actions: ["click"],
        },
      ];
    }
    throw new Error(`unknown mock route ${route}`);
  }

  function observe({ tab = "t1" } = {}) {
    seq += 1;
    return {
      tab,
      url: url(),
      documentEpoch: epoch,
      observationSeq: seq,
      coverage: "complete_in_scope",
      freshness: "observed",
      text: pageText(),
      entities: entities(),
    };
  }

  function goto({ tab = "t1", url: targetUrl = "/login" } = {}) {
    const path = String(targetUrl).replace(PAGE, "");
    if (path.startsWith("/list")) {
      route = "list";
    } else if (path.startsWith("/renamed")) {
      route = "renamed";
    } else if (path.startsWith("/secure")) {
      route = "secure";
    } else {
      route = "login";
    }
    epoch += 1;
    return observe({ tab });
  }

  function act({ tab = "t1", entityId, action, value } = {}) {
    const entity = entities().find((entry) => entry.id === entityId);
    if (!entity) {
      return { status: "failed", detail: `entity ${entityId} is not in the observation` };
    }
    if (typeof unknownOn === "function" && unknownOn({ entityId, action })) {
      apply({ entityId, action, value });
      return { status: "unknown", detail: "mock lost the response after dispatch" };
    }
    const result = apply({ entityId, action, value });
    return result ?? { status: "ok" };
  }

  function apply({ entityId, action, value }) {
    if (action === "fill") {
      if (entityId === "username") {
        username = String(value ?? "");
      } else if (entityId === "password") {
        password = String(value ?? "");
      } else if (entityId === "report-date") {
        dateValue = String(value ?? "");
      } else {
        return { status: "failed", detail: `cannot fill ${entityId}` };
      }
      return { status: "ok" };
    }
    if (action !== "click") {
      return { status: "failed", detail: `unsupported action ${action}` };
    }
    if (entityId === "login") {
      if (username === VALID_USER && password === VALID_PASSWORD) {
        route = "secure";
        epoch += 1;
        flash = "You logged into a secure area!";
      } else {
        flash = "Your username is invalid!";
      }
      return { status: "ok" };
    }
    if (entityId === "logout") {
      route = "login";
      epoch += 1;
      flash = "You logged out of the secure area!";
      password = "";
      return { status: "ok" };
    }
    if (entityId === "row1-delete" || entityId === "row2-delete") {
      deleted.add(entityId);
      flash = "Deleted";
      return { status: "ok" };
    }
    if (entityId === "save" || entityId === "submit") {
      flash = "Saved";
      return { status: "ok" };
    }
    return { status: "failed", detail: `cannot click ${entityId}` };
  }

  async function call(tool, args = {}, { tab } = {}) {
    if (tool === "mock.observe") {
      return observe({ tab });
    }
    if (tool === "mock.goto") {
      return goto({ tab, url: args.url });
    }
    if (tool === "mock.fill") {
      const entity = entities().find(
        (entry) => entry.id === args.entityId || entry.name === args.name,
      );
      if (!entity) {
        throw new Error(`no entity ${args.entityId ?? args.name}`);
      }
      const result = act({ tab, entityId: entity.id, action: "fill", value: args.value });
      if (result.status !== "ok") {
        throw new Error(result.detail);
      }
      return { ok: true, entityId: entity.id };
    }
    if (tool === "mock.click") {
      const entity = entities().find(
        (entry) => entry.id === args.entityId || entry.name === args.name,
      );
      if (!entity) {
        throw new Error(`no entity ${args.entityId ?? args.name}`);
      }
      const result = act({ tab, entityId: entity.id, action: "click" });
      if (result.status === "unknown") {
        throw new Error("response lost");
      }
      if (result.status !== "ok") {
        throw new Error(result.detail);
      }
      return { ok: true, entityId: entity.id, url: url() };
    }
    throw new Error(`mock transport has no tool ${tool}`);
  }

  function tabs({ action = "list" } = {}) {
    if (action === "list") {
      return [{ id: "t1", url: url(), active: true }];
    }
    return { status: "unsupported", detail: `mock tabs ${action}` };
  }

  return {
    call,
    goto,
    observe,
    act,
    tabs,
    getDate: () => clock(),
    page: () => ({ route, url: url(), username, password, dateValue, flash }),
    normalized: () => normalizeObservation(observe()),
  };
}
