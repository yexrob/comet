// `open`, for runs without a window too (`nsh test` without `--target`):
// nothing is drawn there, so a picture is passed over. All else is tested. The
// app speaks Chinese, unless a test asks for another language.
import { open as start } from "nsh/test";

export const open: typeof start = async (entry, options) => {
  // Its menus are then the ones of the development host.
  const app = await start(entry, { platform: "macos", locale: "zh-CN", ...options });
  return new Proxy(app, {
    get(target, name) {
      const value = Reflect.get(target, name, target);
      if (typeof value !== "function") return value;
      if (name !== "screenshot") return value.bind(target);
      return async (...how: unknown[]) => {
        try {
          return await value.apply(target, how);
        } catch (error) {
          if (!String(error).includes("needs a real platform")) throw error;
        }
      };
    },
  });
};
