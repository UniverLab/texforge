# letria — hoja de referencia

Referencia compacta para agentes. El detalle completo vive en `letria skill`;
esto es la tabla de bolsillo.

## Comandos

| Comando | Qué hace |
|---|---|
| `letria new <name>` | crea un proyecto |
| `letria new <name> -t <template>` | crea con otro template |
| `letria new <name> --values <file>` | rellena placeholders desde TOML/YAML |
| `letria init` | wizard: crear o migrar |
| `letria build` | compila a PDF |
| `letria build --watch` | recompila al guardar |
| `letria build --reproducible` | PDF byte a byte reproducible |
| `letria clean` | borra artefactos de build |
| `letria fmt` | formatea `.tex` y `.bib` |
| `letria fmt --check` | verifica sin modificar |
| `letria check` | linter + ortografía |
| `letria check --deny-warnings` | warnings como errores |
| `letria spell add <words>` | agrega al diccionario personal |
| `letria spell add --local <words>` | agrega al proyecto |
| `letria spell list` | lista el diccionario |
| `letria spell remove <words>` | quita palabras |
| `letria outline` | árbol de secciones |
| `letria outline --json` | árbol en JSON |
| `letria stats` | palabras por sección |
| `letria stats --by file` | palabras por archivo |
| `letria stats --json` | conteo en JSON |
| `letria preview` | PDF a PNG |
| `letria preview --page <N>` | una sola página |
| `letria preview --scale <N>` | escala de rasterizado |
| `letria preview --out <DIR>` | directorio de salida |
| `letria pdf text` | texto como lo lee un ATS |
| `letria pdf info` | páginas, fuentes, metadatos |
| `letria pdf pages` | sección que abre cada página |
| `letria pdf check` | fuente vs PDF |
| `letria doctor` | diagnostica el entorno |
| `letria config` | wizard de configuración |
| `letria config list` | muestra la configuración |
| `letria template list` | instalados + registry |
| `letria template add <name>` | instala un template |
| `letria template remove <name>` | desinstala |
| `letria template validate <name>` | valida compatibilidad |
| `letria template refresh` | refresca la caché |
| `letria update` | actualiza el binario |
| `letria update --check` | solo consulta |
| `letria uninstall` | borra lo gestionado |
| `letria skill` | imprime el skill embebido |
| `letria skill --references` | skill + referencias |
| `letria skill --list` | nombres de referencias |

## Códigos de salida

| Código | Significado |
|---|---|
| `0` | éxito |
| `1` | el comando falló (lint, build, formato pendiente, actualización disponible) |
| `2` | uso inválido o chequeo de `update` incompleto |

## `project.toml` mínimo

```toml
[documento]
titulo = "mi-tesis"
autor = "Author"
template = "general"

[compilacion]
entry = "main.tex"
bibliografia = "bib/references.bib"

[highlight]
style = "light"   # light | light-mono | dark | dark-mono | ink
```

## Listados

```latex
\begin{code}[lang=rust, file=src/lib.rs, lines=10-40, style=ink, numbers=true]
\end{code}
```

`file=` es relativo a la raíz y no puede escapar del proyecto; `lines=` acepta
`10-40`, `10-`, `-40` o `25` y exige `file=`. Sin `lang=` el lenguaje se infiere
de la extensión.

## Diagramas

```latex
\begin{mermaid}[width=0.8\linewidth, caption=Flujo, pos=t]
flowchart LR
  A --> B
\end{mermaid}
```

`mermaid`, `graphviz` y `d2` comparten las opciones `width`, `caption` y `pos`.
Todo se renderiza en Rust puro: sin Node.js, sin binarios externos.
