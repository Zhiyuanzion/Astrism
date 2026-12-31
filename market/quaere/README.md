# Quaere

在 Astrism 插件市场的「科研」分类找到 Quaere，按需下载安装；也可直接导入 `package-v2.json`。进入需要的项目并转换为 Quaere。也可从左上角 Core / Pro / Quaere 切换，新建项目默认使用当前 Quaere 类型；添加已有文件夹不会自动转换。其他项目不受影响；项目类型不会因插件停用而被改回。

- **Lumen**：实际运行/调试的命令、时间、状态、退出码与输出；可补录实验组、参数、指标、数据/产物路径和结论，比较各次实验。
- **IRIS Analyze**：读取项目中的 CSV、TSV、JSON、JSONL，生成折线、柱状、散点、直方图及数据表；也可以比较实验记录中的指标。
- **文献库**：记录标题、作者、DOI/arXiv、年份、期刊/会议、标签、引用键、原文文件和笔记，复用 Astrism 文件预览，导出 BibTeX。引用、支持、反驳、方法及实验证据关系由用户明确录入，不将语义相似度冒充引用。

数据保存在项目 `.astrism/extensions/quaere` 内，原始数据、PDF、实验文件由项目自身管理，插件不复制和上传这些文件。

参考：[MLflow Tracking](https://mlflow.org/docs/latest/ml/tracking/)、[DVC Experiments](https://doc.dvc.org/user-guide/experiment-management)、[Zotero](https://www.zotero.org/support/kb/library_items)、[Vega-Lite](https://vega.github.io/vega-lite/)、[OpenAlex](https://help.openalex.org/how-to/api-recipes/)。

更新源码后执行 `node market/quaere/pack.mjs` 重建可安装包。
