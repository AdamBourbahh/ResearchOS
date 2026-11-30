# Generates a small linked research workspace (notes with math, wikilinks, transclusion, a .bib).
param([Parameter(Mandatory)][string]$ws)
if (Test-Path $ws) { Remove-Item -Recurse -Force $ws }
New-Item -ItemType Directory -Force "$ws\.researchos", "$ws\notes", "$ws\library" | Out-Null
function W($p, $t) { [IO.File]::WriteAllText("$ws\$p", $t) }
W ".researchos\workspace.toml" "version = 1`nname = `"Transformers KB`"`nkind = `"research`"`n"
W "notes\attention.md" "---`ntitle: Attention`naliases: [self-attention]`ntags: [ml]`n---`n# Attention`n`nScaled dot-product attention: `$\mathrm{softmax}(QK^T/\sqrt{d_k})V`$ from [@vaswani2017].`n`n`$`$`nA = \frac{QK^T}{\sqrt{d_k}}`n`$`$`n`nSee [[Transformer]] and [[Positional encoding|positions]].`n"
W "notes\transformer.md" "# Transformer`n`nStacks of [[Attention]] layers with residuals. Embeds the definition:`n`n![[attention]]`n`nRelated: [[Missing idea]].`n"
W "notes\positional-encoding.md" "# Positional encoding`n`nSinusoidal encodings let attention use order. Self-attention is permutation invariant.`n"
W "notes\rnn.md" "# RNN`n`nBefore attention, sequence models were recurrent.`n"
W "library\refs.bib" "@inproceedings{vaswani2017,`n  title = {Attention Is All You Need},`n  author = {Vaswani, Ashish and Shazeer, Noam and Parmar, Niki},`n  booktitle = {NeurIPS},`n  year = {2017},`n  eprint = {1706.03762}, archivePrefix = {arXiv}`n}`n@article{he2016,`n  title = {Deep Residual Learning for Image Recognition},`n  author = {He, Kaiming and Zhang, Xiangyu},`n  journal = {CVPR}, year = 2016`n}`n"
"ok $ws"
