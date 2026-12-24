// The Mac that Comet runs on is a computer of its own list (COMET_MAC_CLIENT,
// COMET_DEMO_HERE).
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
test(`this Mac, ${colorScheme}`, async () => {
  const app = await open("..", { network: "live", colorScheme, width: 1120, height: 740 });
  const shot = (name: string) => app.screenshot(`.nsh/shots/here-${name}-${colorScheme}.png`);
  await app.waitFor("这台 Mac", { timeout: 20000 });
  await app.press("核对 >> nth=0");
  await app.press("一致，继续");
  await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
  await app.wait(900);
  await shot("home");
  // Its own screen is no place to go to.
  await app.press("label:电脑菜单 >> nth=0");
  await expect(app.chooseMenuItem("远程桌面")).rejects.toThrow();
  await app.press("label:电脑菜单 >> nth=0");
  await app.chooseMenuItem("编辑电脑");
  await app.waitFor("就是你现在用的这台，不用配对，也不用打开远程登录。");
  expect(app.accessibility("删除这台电脑")).toBe(null);
  await app.wait(600);
  await shot("edit");
}, 60000);
}
