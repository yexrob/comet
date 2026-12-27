// The panel through all it can be, with a phone and a screen that are not
// there (COMET_MAC_DEMO: a folder to try things out in).
import { expect, test } from "nsh/test";
import { open } from "../../tests/open";

// One at a time, each with an empty folder.
for (const colorScheme of ["light", "dark"] as const) {
test(`sets up, pairs and is watched, ${colorScheme}`, async () => {
  const app = await open("..", { network: "live", colorScheme });
  const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
  await app.waitFor("设置这台电脑", { timeout: 10000 });
  await app.wait(500);
  await shot("setup");
  await app.press("label:允许 >> nth=0");
  await app.wait(300);
  expect(app.texts()).toContain("还差 1 步");
  await app.press("label:允许");
  await app.waitFor("label:配对二维码");
  await app.wait(500);
  await shot("code");
  await app.press("label:复制链接");
  await app.waitFor("已复制，到那台 Mac 的 Comet 里粘贴");
  await shot("code-copied");
  // The made-up phone scans by itself.
  await app.waitFor("已准备好", { timeout: 8000 });
  await app.wait(400);
  await shot("ready");
  await app.hover("label:取消配对…");
  await app.wait(300);
  await shot("ready-over");
  await app.waitFor("正在被控制", { timeout: 8000 });
  await app.wait(1600);
  await shot("watched");
  await app.press("结束控制");
  await app.waitFor("已准备好");
  // What is run around moving windows is kept when it is saved.
  await app.press("label:窗口命令");
  await app.waitFor("label:动窗口之前");
  expect(app.shows("label:保存")).toBe(false);
  await app.type("label:动窗口之前", "true --off");
  await app.type("label:窗口放回之后", "true --on");
  await app.wait(400);
  await shot("commands");
  await app.press("label:保存");
  await app.waitUntil(() => !app.shows("label:保存"));
  await app.press("label:窗口命令");
  await app.wait(300);
  expect(app.shows("label:动窗口之前")).toBe(false);
  await app.press("label:允许连接");
  await app.wait(400);
  await shot("paused");
  expect(app.texts()).toContain("已暂停");
  // The other way round: a window to other computers.
  await app.press("label:打开终端窗口");
  await app.waitFor("还没有电脑", { timeout: 8000 });
  await app.wait(500);
  expect(app.shows("添加电脑")).toBe(true);
});
}
