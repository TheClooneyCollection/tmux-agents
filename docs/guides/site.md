# Landing page

Build and preview from the repository root (Python 3, standard library only):

```sh
python3 site/build.py
python3 ci/site.py
python3 -m http.server 8080 --directory site/_out
```

Open `http://localhost:8080/` for English or `/zh.html` for Chinese. The generated `site/_out/` directory is ignored. Source, translations and sample data live in `site/build.py`; artwork lives in `site/assets/`. The demo extracts the current board HTML from `bin/tmux-agents-board-serve.py` without importing or running the server. It serves only sample mission data.

The Pages workflow builds and deploys when changes to `site/` or the board server reach `main`, or when manually dispatched on `main`. It publishes the `site/CNAME` domain. Repository Pages configuration and DNS are separate setup steps; this change does not enable either. Development branches do not deploy.

## 中文

在仓库根目录运行上述命令即可构建、检查和预览，只需要 Python 3 标准库。英文首页是 `http://localhost:8080/`，中文页是 `/zh.html`。构建目录 `site/_out/` 已忽略；页面、翻译和示例数据在 `site/build.py`，图片在 `site/assets/`。演示看板从当前服务端源码提取 HTML，不导入或启动服务，只展示示例任务。

`site/` 或看板服务端的修改进入 `main` 后会触发 Pages 部署，也可以在 `main` 上手动触发。域名由 `site/CNAME` 指定。Pages 仓库设置和 DNS 需要单独配置，本次修改不会启用它们。开发分支不会部署。
