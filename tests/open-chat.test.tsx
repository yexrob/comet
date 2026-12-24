// An agent of the open format, from skills/comet-chat: a turn from the phone.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`another agent talks, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("示例", { timeout: 20000 });
    await app.wait(500);
    await app.press("示例");
    await app.waitFor("发给 示例 Agent", { timeout: 20000 });
    await app.type("发给 示例 Agent", "把按钮改高一点");
    await app.press("label:发送");
    await app.waitFor("允许一次", { timeout: 20000 });
    await app.wait(500);
    await app.screenshot(`.nsh/shots/open-asks-${colorScheme}.png`);
    await app.press("允许一次");
    await app.wait(3500);
    await app.screenshot(`.nsh/shots/open-done-${colorScheme}.png`);
    expect(app.texts().join("\n")).toContain("12/12");
    expect(app.texts()).not.toContain("允许一次");
    // What runs can be stopped.
    expect(app.count("label:停止")).toBe(0);
    await app.type("label:发消息", "慢一点再来一次");
    await app.press("label:发送");
    await app.waitFor("允许一次", { timeout: 20000 });
    await app.press("允许一次");
    await app.waitFor("运行：跑一遍测试", { timeout: 5000 });
    await app.wait(400);
    await app.screenshot(`.nsh/shots/stop-${colorScheme}.png`);
    await app.press("label:停止");
    await app.waitFor("已中断", { timeout: 3000 });
    await app.wait(600);
    expect(app.count("label:停止")).toBe(0);
  });
}
