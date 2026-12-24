// The first page while the computer does not answer yet. COMET_DEMO names an
// address that never does.
import { test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`the way in, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    await app.waitFor("正在连接 Mac Studio", { timeout: 5000 });
    await app.wait(700);
    await app.screenshot(`.nsh/shots/way-in-${colorScheme}.png`);
    await app.waitFor("比平时久。看看电脑是否睡眠，或换个网络。", { timeout: 9000 });
    await app.screenshot(`.nsh/shots/way-in-long-${colorScheme}.png`);
  });
}
