// What an agent does at this moment: in its conversation and in the list.
import { expect, test } from "nsh/test";
import { open } from "./open";

for (const colorScheme of ["light", "dark"] as const) {
  test(`the step, its time and what runs beside it, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("换按钮样式", { timeout: 20000 });
    await app.waitFor("运行：在两个浏览器里测试结账页", { timeout: 20000 });
    await app.wait(500);
    await shot("doing-home");
    await app.press("换按钮样式");
    await app.waitFor("后台在跑 2 项", { timeout: 10000 });
    await app.wait(600);
    await shot("doing");
    // One line, and the rest when it is unfolded.
    const row = "label:运行：在两个浏览器里测试结账页，展开这一轮";
    expect(app.layout(row)!.height).toBe(44);
    const time = () => app.texts().find((t: string) => t.includes("本轮")) ?? "";
    expect(time()).toBe("");
    await app.press(row);
    await app.wait(500);
    const before = time();
    expect(before).toContain("共 7 步，这是最近 3 步");
    await app.wait(1500);
    expect(time()).not.toBe(before);
    expect(app.texts()).toContain("持续构建页面");
    expect(app.texts()).toContain("检查无障碍");
    expect(app.texts().filter((t: string) => t.includes("在两个浏览器里测试结账页")).length).toBe(2);
    await app.waitFor("运行：检查代码格式", { timeout: 5000 });
    await app.wait(500);
    await shot("doing-open");
  }, 60000);

  test(`each opens: a command with its output, an agent with its work, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    const shot = (name: string) => app.screenshot(`.nsh/shots/${name}-${colorScheme}.png`);
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("换按钮样式", { timeout: 20000 });
    await app.wait(500);
    await app.press("换按钮样式");
    await app.waitFor("后台在跑 2 项", { timeout: 10000 });
    await app.waitFor("读取 Form.tsx", { timeout: 8000 });
    await shot("doing-more");
    await app.press("label:看 检查无障碍");
    await app.waitFor("先看表单里每个输入框有没有名字。", { timeout: 8000 });
    await app.wait(700);
    await shot("side-agent");
    await app.press("label:关闭");
    await app.wait(700);
    await app.press("label:看 持续构建页面");
    await app.waitFor("built in 412ms", { timeout: 8000 });
    await app.wait(700);
    await shot("side-command");
    await app.press("label:关闭");
    await app.wait(700);
  }, 60000);

  test(`results are in the menu, not under the words, ${colorScheme}`, async () => {
    const app = await open("..", { network: "live", colorScheme });
    await app.waitFor("核对", { timeout: 20000 });
    await app.wait(500);
    await app.press("核对");
    await app.press("一致，继续");
    await app.waitFor("给结账页加上 Apple Pay", { timeout: 20000 });
    await app.wait(700);
    await app.press("给结账页加上 Apple Pay");
    await app.waitFor("支持的设备会显示 Apple Pay，其他设备仍走银行卡表单。", { timeout: 20000 });
    expect(app.texts()).not.toContain("电脑上的网页");
  }, 60000);
}
