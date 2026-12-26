import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, '..');
const require = createRequire(import.meta.url);

const SCAN_ROOTS = [
  path.join(REPO_ROOT, 'src/renderer/src'),
  path.join(REPO_ROOT, 'src/shared'),
];
const INCLUDED_EXTS = new Set(['.ts', '.tsx', '.js', '.jsx', '.css']);
const AST_EXTS = new Set(['.ts', '.tsx', '.js', '.jsx']);
const SKIP_FILES = new Set(['src/shared/generatedTokens.ts']);
const BASELINE_RULES = new Set([
  'tw-dropped-var-opacity',
  'try-use-i18n',
]);
const BASELINE_CAPS = {
  'no-raw-tonal-var-bg': 0,
  'no-raw-border-var': 0,
};

const DANGEROUS_DOM_PROPS = new Set([
  'dangerouslySetInnerHTML',
  'innerHTML',
  'outerHTML',
  'insertAdjacentHTML',
]);
const NATIVE_DIALOG_NAMES = new Set(['alert', 'confirm', 'prompt']);
const GLOBAL_RECEIVER_NAMES = new Set(['window', 'globalThis', 'self']);
const UPPER_SNAKE_RE = /^[A-Z][A-Z0-9_]{2,}$/;
const HOOK_NAME_RE = /^use[A-Z]/;
const COMPONENT_NAME_RE = /^[A-Z]/;
const HOC_WRAPPERS = new Set(['memo', 'forwardRef']);

function collectFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectFiles(full, out);
    } else if (entry.isFile() && INCLUDED_EXTS.has(path.extname(entry.name))) {
      const rel = path.relative(REPO_ROOT, full).replace(/\\/g, '/');
      if (!SKIP_FILES.has(rel)) {
        out.push({ full, rel });
      }
    }
  }
  return out;
}

function canStartRegex(prevNonSpace) {
  return (
    !prevNonSpace ||
    '(=,:;[!&|?{}\n+-*%^~<>'.includes(prevNonSpace)
  );
}

/**
 * Replace JS/TS/CSS comments with spaces (preserving newlines) so code-pattern
 * rules do not trigger on documentation comments mentioning banned APIs.
 */
function stripCommentsPreservingLines(source, isCss) {
  let out = '';
  let i = 0;
  const len = source.length;
  let quote = null;
  let inRegex = false;
  let inRegexClass = false;
  let prevNonSpace = '';

  while (i < len) {
    const ch = source[i];
    const next = source[i + 1];

    if (quote) {
      out += ch;
      if (ch === '\\' && i + 1 < len) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === quote) {
        quote = null;
        prevNonSpace = ch;
      }
      i += 1;
      continue;
    }

    if (inRegex) {
      out += ch;
      if (ch === '\\' && i + 1 < len) {
        out += next;
        i += 2;
        continue;
      }
      if (ch === '[') inRegexClass = true;
      else if (ch === ']') inRegexClass = false;
      else if (ch === '/' && !inRegexClass) {
        inRegex = false;
        prevNonSpace = ')';
      } else if (ch === '\n') {
        inRegex = false;
        inRegexClass = false;
        prevNonSpace = '\n';
      }
      i += 1;
      continue;
    }

    if (ch === '/' && next === '*') {
      out += '  ';
      i += 2;
      while (i < len && !(source[i] === '*' && source[i + 1] === '/')) {
        out += source[i] === '\n' ? '\n' : ' ';
        i += 1;
      }
      if (i < len) {
        out += '  ';
        i += 2;
      }
      continue;
    }

    if (!isCss && ch === '/' && next === '/') {
      out += '  ';
      i += 2;
      while (i < len && source[i] !== '\n') {
        out += ' ';
        i += 1;
      }
      continue;
    }

    if (!isCss && ch === '/' && canStartRegex(prevNonSpace)) {
      inRegex = true;
      out += ch;
      i += 1;
      continue;
    }

    if (ch === '"' || ch === "'" || (!isCss && ch === '`')) {
      quote = ch;
    }
    if (!/\s/.test(ch)) {
      prevNonSpace = ch;
    } else if (ch === '\n') {
      prevNonSpace = '\n';
    }
    out += ch;
    i += 1;
  }

  return out;
}

function lineNumberAt(text, index) {
  let line = 1;
  for (let i = 0; i < index; i += 1) {
    if (text.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

async function loadTypeScript() {
  try {
    return require('typescript');
  } catch {
    try {
      const mod = await import('typescript');
      return mod.default ?? mod;
    } catch {
      return null;
    }
  }
}

function getScriptKind(ts, ext) {
  if (ext === '.tsx') return ts.ScriptKind.TSX;
  if (ext === '.jsx') return ts.ScriptKind.JSX;
  if (ext === '.js') return ts.ScriptKind.JS;
  return ts.ScriptKind.TS;
}

function collectBindingNames(ts, nameNode, out) {
  if (!nameNode) return;
  if (ts.isIdentifier(nameNode)) {
    out.add(nameNode.text);
    return;
  }
  if (ts.isObjectBindingPattern(nameNode) || ts.isArrayBindingPattern(nameNode)) {
    for (const el of nameNode.elements) {
      if (ts.isBindingElement(el)) {
        collectBindingNames(ts, el.name, out);
      }
    }
  }
}

function collectScopeBindings(ts, node) {
  const names = new Set();
  const addFromStatements = (stmts) => {
    for (const stmt of stmts) {
      if (ts.isVariableStatement(stmt)) {
        for (const decl of stmt.declarationList.declarations) {
          collectBindingNames(ts, decl.name, names);
        }
      } else if (ts.isFunctionDeclaration(stmt) && stmt.name) {
        names.add(stmt.name.text);
      } else if (ts.isClassDeclaration(stmt) && stmt.name) {
        names.add(stmt.name.text);
      } else if (ts.isImportDeclaration(stmt) && stmt.importClause) {
        if (stmt.importClause.name) {
          names.add(stmt.importClause.name.text);
        }
        const named = stmt.importClause.namedBindings;
        if (named && ts.isNamespaceImport(named)) {
          names.add(named.name.text);
        } else if (named && ts.isNamedImports(named)) {
          for (const spec of named.elements) {
            names.add(spec.name.text);
          }
        }
      }
    }
  };

  if (ts.isSourceFile(node) || ts.isBlock(node) || ts.isModuleBlock(node)) {
    addFromStatements(node.statements);
  } else if (ts.isCaseBlock(node)) {
    for (const clause of node.clauses) {
      addFromStatements(clause.statements);
    }
  } else if (ts.isCatchClause(node) && node.variableDeclaration) {
    collectBindingNames(ts, node.variableDeclaration.name, names);
  } else if (
    ts.isForStatement(node) ||
    ts.isForInStatement(node) ||
    ts.isForOfStatement(node)
  ) {
    if (node.initializer && ts.isVariableDeclarationList(node.initializer)) {
      for (const decl of node.initializer.declarations) {
        collectBindingNames(ts, decl.name, names);
      }
    }
  }

  if (
    ts.isFunctionLike(node) &&
    node.parameters
  ) {
    for (const param of node.parameters) {
      collectBindingNames(ts, param.name, names);
    }
    if ('name' in node && node.name && ts.isIdentifier(node.name)) {
      names.add(node.name.text);
    }
  }

  return names;
}

function isGlobalOrBare(ts, expr, targetName) {
  if (ts.isIdentifier(expr)) {
    return expr.text === targetName;
  }
  return (
    ts.isPropertyAccessExpression(expr) &&
    ts.isIdentifier(expr.expression) &&
    GLOBAL_RECEIVER_NAMES.has(expr.expression.text) &&
    expr.name.text === targetName
  );
}

function isDocumentWrite(ts, expr) {
  if (!ts.isPropertyAccessExpression(expr)) return false;
  if (expr.name.text !== 'write' && expr.name.text !== 'writeln') return false;
  const target = expr.expression;
  if (ts.isIdentifier(target) && target.text === 'document') return true;
  return (
    ts.isPropertyAccessExpression(target) &&
    ts.isIdentifier(target.expression) &&
    GLOBAL_RECEIVER_NAMES.has(target.expression.text) &&
    target.name.text === 'document'
  );
}

function isHocCall(ts, node) {
  if (!ts.isCallExpression(node)) return false;
  const expr = node.expression;
  if (ts.isIdentifier(expr) && HOC_WRAPPERS.has(expr.text)) return true;
  return (
    ts.isPropertyAccessExpression(expr) &&
    ts.isIdentifier(expr.expression) &&
    expr.expression.text === 'React' &&
    HOC_WRAPPERS.has(expr.name.text)
  );
}

function getFunctionComponentOrHookName(ts, fnNode) {
  if ('name' in fnNode && fnNode.name && ts.isIdentifier(fnNode.name)) {
    return fnNode.name.text;
  }
  let cur = fnNode.parent;
  while (cur && (ts.isParenthesizedExpression(cur) || isHocCall(ts, cur))) {
    cur = cur.parent;
  }
  if (cur && ts.isVariableDeclaration(cur) && ts.isIdentifier(cur.name)) {
    return cur.name.text;
  }
  return null;
}

function isReactComponentOrHook(ts, fnNode) {
  const name = getFunctionComponentOrHookName(ts, fnNode);
  if (!name) return false;
  return COMPONENT_NAME_RE.test(name) || HOOK_NAME_RE.test(name);
}

function getHookCallName(ts, callExpr) {
  const expr = callExpr.expression;
  if (ts.isIdentifier(expr) && HOOK_NAME_RE.test(expr.text)) {
    return expr.text;
  }
  if (
    ts.isPropertyAccessExpression(expr) &&
    ts.isIdentifier(expr.expression) &&
    expr.expression.text === 'React' &&
    HOOK_NAME_RE.test(expr.name.text)
  ) {
    return `React.${expr.name.text}`;
  }
  return null;
}

function isShadowed(name, scopeStack) {
  for (let i = scopeStack.length - 1; i >= 0; i -= 1) {
    if (scopeStack[i].has(name)) return true;
  }
  return false;
}

function getPropertyNameText(ts, nameNode) {
  if (!nameNode) return null;
  if (ts.isIdentifier(nameNode) || ts.isStringLiteralLike(nameNode)) {
    return nameNode.text;
  }
  return null;
}

function runTsAstChecks(ts, full, rel, raw) {
  const ext = path.extname(full);
  const isLocale = rel.includes('/i18n/locales/');
  const sf = ts.createSourceFile(full, raw, ts.ScriptTarget.Latest, true, getScriptKind(ts, ext));
  const out = [];
  const seenComments = new Set();

  const report = (pos, rule, snippet) => {
    const { line } = sf.getLineAndCharacterOfPosition(pos);
    out.push({
      file: rel,
      line: line + 1,
      rule,
      snippet: snippet.replace(/\s+/g, ' ').trim().slice(0, 80),
    });
  };

  const scanCommentRanges = (ranges) => {
    if (!ranges) return;
    for (const range of ranges) {
      const key = `${range.pos}:${range.end}`;
      if (seenComments.has(key)) continue;
      seenComments.add(key);
      const comment = raw.slice(range.pos, range.end);
      const tsMatch = comment.match(/@ts-(?:ignore|expect-error)\b/);
      if (tsMatch) {
        report(range.pos, 'ast-ts-directive', tsMatch[0]);
      }
      const eslintMatch = comment.match(/\beslint-disable\b/);
      if (eslintMatch) {
        report(range.pos, 'ast-eslint-disable', eslintMatch[0]);
      }
    }
  };

  const checkComments = (node) => {
    scanCommentRanges(ts.getLeadingCommentRanges(raw, node.pos));
    scanCommentRanges(ts.getTrailingCommentRanges(raw, node.end));
  };

  const scopeStack = [];
  const fnStack = [];

  const isScopeNode = (node) =>
    ts.isSourceFile(node) ||
    ts.isBlock(node) ||
    ts.isModuleBlock(node) ||
    ts.isCaseBlock(node) ||
    ts.isCatchClause(node) ||
    ts.isForStatement(node) ||
    ts.isForInStatement(node) ||
    ts.isForOfStatement(node) ||
    ts.isFunctionLike(node);

  const visit = (node) => {
    checkComments(node);

    if (node.kind === ts.SyntaxKind.AnyKeyword) {
      report(node.getStart(sf), 'ast-explicit-any', 'any');
    }

    const pushedScope = isScopeNode(node);
    if (pushedScope) {
      scopeStack.push(collectScopeBindings(ts, node));
    }

    const isFn =
      ts.isFunctionDeclaration(node) ||
      ts.isFunctionExpression(node) ||
      ts.isArrowFunction(node) ||
      ts.isMethodDeclaration(node);

    if (isFn) {
      fnStack.push({
        isComponentOrHook: isReactComponentOrHook(ts, node),
        controlDepth: 0,
      });
    }

    if (!isLocale) {
      if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name) && node.name.text === 'dangerouslySetInnerHTML') {
        report(node.getStart(sf), 'ast-dangerous-dom-eval', 'dangerouslySetInnerHTML');
      } else if (ts.isPropertyAssignment(node) && getPropertyNameText(ts, node.name) === 'dangerouslySetInnerHTML') {
        report(node.getStart(sf), 'ast-dangerous-dom-eval', 'dangerouslySetInnerHTML');
      } else if (ts.isPropertyAccessExpression(node) && DANGEROUS_DOM_PROPS.has(node.name.text)) {
        report(node.getStart(sf), 'ast-dangerous-dom-eval', `.${node.name.text}`);
      } else if (
        ts.isElementAccessExpression(node) &&
        ts.isStringLiteralLike(node.argumentExpression) &&
        DANGEROUS_DOM_PROPS.has(node.argumentExpression.text)
      ) {
        report(node.getStart(sf), 'ast-dangerous-dom-eval', `[${node.argumentExpression.text}]`);
      } else if (
        ts.isExpressionStatement(node) &&
        ts.isVoidExpression(node.expression) &&
        ts.isIdentifier(node.expression.expression) &&
        UPPER_SNAKE_RE.test(node.expression.expression.text)
      ) {
        report(node.getStart(sf), 'ast-dead-void-const', `void ${node.expression.expression.text};`);
      } else if (ts.isNewExpression(node) && isGlobalOrBare(ts, node.expression, 'Function')) {
        if (!ts.isIdentifier(node.expression) || !isShadowed('Function', scopeStack)) {
          report(node.getStart(sf), 'ast-dangerous-dom-eval', 'new Function(...)');
        }
      } else if (ts.isCallExpression(node)) {
        const expr = node.expression;
        if (isGlobalOrBare(ts, expr, 'eval')) {
          if (!ts.isIdentifier(expr) || !isShadowed('eval', scopeStack)) {
            report(node.getStart(sf), 'ast-dangerous-dom-eval', 'eval(...)');
          }
        } else if (isDocumentWrite(ts, expr)) {
          report(node.getStart(sf), 'ast-dangerous-dom-eval', `${expr.getText(sf)}(...)`);
        } else if (
          ts.isPropertyAccessExpression(expr) &&
          ts.isIdentifier(expr.expression) &&
          GLOBAL_RECEIVER_NAMES.has(expr.expression.text) &&
          NATIVE_DIALOG_NAMES.has(expr.name.text)
        ) {
          report(node.getStart(sf), 'ast-native-dialog', `${expr.expression.text}.${expr.name.text}(...)`);
        } else if (
          ts.isIdentifier(expr) &&
          NATIVE_DIALOG_NAMES.has(expr.text) &&
          !isShadowed(expr.text, scopeStack)
        ) {
          report(node.getStart(sf), 'ast-native-dialog', `${expr.text}(...)`);
        }

        const frame = fnStack[fnStack.length - 1];
        if (frame && frame.isComponentOrHook && frame.controlDepth > 0) {
          const hookName = getHookCallName(ts, node);
          if (hookName) {
            report(node.getStart(sf), 'ast-conditional-hook', `${hookName}(...)`);
          }
        }
      }
    }

    const frame = fnStack[fnStack.length - 1];
    if (!isLocale && frame && frame.isComponentOrHook && ts.isIfStatement(node)) {
      visit(node.expression);
      frame.controlDepth += 1;
      visit(node.thenStatement);
      if (node.elseStatement) {
        visit(node.elseStatement);
      }
      frame.controlDepth -= 1;
    } else if (!isLocale && frame && frame.isComponentOrHook && ts.isSwitchStatement(node)) {
      visit(node.expression);
      frame.controlDepth += 1;
      visit(node.caseBlock);
      frame.controlDepth -= 1;
    } else if (
      !isLocale &&
      frame &&
      frame.isComponentOrHook &&
      (ts.isForStatement(node) ||
        ts.isForInStatement(node) ||
        ts.isForOfStatement(node) ||
        ts.isWhileStatement(node) ||
        ts.isDoStatement(node))
    ) {
      if (ts.isForStatement(node)) {
        if (node.initializer) visit(node.initializer);
        if (node.condition) visit(node.condition);
        if (node.incrementor) visit(node.incrementor);
      } else if (ts.isForInStatement(node) || ts.isForOfStatement(node)) {
        visit(node.initializer);
        visit(node.expression);
      } else {
        visit(node.expression);
      }
      frame.controlDepth += 1;
      visit(node.statement);
      frame.controlDepth -= 1;
    } else {
      ts.forEachChild(node, visit);
    }

    if (isFn) {
      fnStack.pop();
    }
    if (pushedScope) {
      scopeStack.pop();
    }
  };

  visit(sf);
  return out;
}

const RULES = [
  {
    id: 'as-any',
    description: 'Avoid `as any` type assertions',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bas\s+any\b/g,
  },
  {
    id: 'as-unknown-as',
    description: 'Avoid double `as unknown as` casts',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bas\s+unknown\s+as\b/g,
  },
  {
    id: 'ts-ignore-expect-error',
    description: 'Avoid `@ts-ignore` / `@ts-expect-error` suppressions',
    scanRaw: true,
    codeOnly: true,
    pattern: /@ts-(?:ignore|expect-error)\b/g,
  },
  {
    id: 'eslint-disable',
    description: 'Avoid `eslint-disable` suppressions',
    scanRaw: true,
    codeOnly: true,
    pattern: /\beslint-disable\b/g,
  },
  {
    id: 'empty-catch',
    description: 'Avoid empty `catch {}` blocks',
    scanRaw: true,
    codeOnly: true,
    pattern: /\bcatch\s*(?:\([^)]*\))?\s*\{\s*\}/g,
  },
  {
    id: 'dangerous-dom-eval',
    description: 'Avoid `dangerouslySetInnerHTML`, `.innerHTML=`, and `eval()`',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bdangerouslySetInnerHTML\b|\.(?:innerHTML|outerHTML|insertAdjacentHTML)\b|\bdocument\.writeln?\s*\(|\beval\s*\(|\bnew\s+Function\s*\(/g,
  },
  {
    id: 'transition-all',
    description: 'Avoid non-compositor `transition-all` utility',
    scanRaw: false,
    codeOnly: false,
    pattern: /\btransition-all\b/g,
  },
  {
    id: 'backdrop-blur',
    description: 'Avoid GPU `backdrop-blur*` utility (zero-blur architecture)',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bbackdrop-blur(?:-[a-z0-9[\]]+)?\b/g,
  },
  {
    id: 'try-use-i18n',
    description: 'Avoid `try { ... useI18n()` (use `useOptionalI18n()`)',
    scanRaw: false,
    codeOnly: true,
    pattern: /\btry\s*\{(?:[^{}]|\{[^{}]*\})*\buseI18n\s*\(/g,
  },
  {
    id: 'console-log',
    description: 'Avoid raw `console.log` calls in renderer/shared source',
    scanRaw: false,
    codeOnly: true,
    pattern: /\bconsole\.log\s*\(/g,
  },
  {
    id: 'tw-dropped-var-opacity',
    description: 'Avoid Tailwind v3 dropped `[var(--...)]/NN` opacity classes (use `color-mix` or RGB `<alpha-value>`)',
    scanRaw: false,
    codeOnly: false,
    pattern: /\[var\(--[^)]+\)\]\/\d+/g,
  },
  {
    id: 'no-raw-tonal-var-bg',
    description: 'Prefer `bg-tonal-*` Tailwind utilities over verbose `bg-[var(--aether-tonal-*)]`',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bbg-\[var\(--aether-tonal-[^\]\s]+\)\]/g,
  },
  {
    id: 'no-raw-border-var',
    description: 'Prefer semantic Tailwind `border-*` utilities over `border-[var(--aether-*)]`',
    scanRaw: false,
    codeOnly: false,
    pattern: /\bborder(?:-[tblrxyse])?-\[var\(--aether-[^\]\s]+\)\]/g,
  },
];

async function main() {
  const allowBaseline = process.argv.includes('--allow-baseline');
  const files = SCAN_ROOTS.flatMap((root) => collectFiles(root));
  const ts = await loadTypeScript();
  let astFilesChecked = 0;

  const violations = [];
  const baselineViolations = [];
  const cappedBuckets = new Map();

  for (const { full, rel } of files) {
    const ext = path.extname(full);
    const isCss = ext === '.css';
    const raw = fs.readFileSync(full, 'utf8');
    const stripped = stripCommentsPreservingLines(raw, isCss);

    for (const rule of RULES) {
      if (rule.codeOnly && isCss) continue;
      const target = rule.scanRaw ? raw : stripped;
      rule.pattern.lastIndex = 0;
      let match;
      while ((match = rule.pattern.exec(target)) !== null) {
        const entry = {
          file: rel,
          line: lineNumberAt(target, match.index),
          rule: rule.id,
          description: rule.description,
          snippet: match[0].replace(/\s+/g, ' ').trim().slice(0, 80),
        };
        if (allowBaseline && BASELINE_RULES.has(rule.id)) {
          baselineViolations.push(entry);
        } else if (Object.prototype.hasOwnProperty.call(BASELINE_CAPS, rule.id)) {
          const bucket = cappedBuckets.get(rule.id) ?? [];
          bucket.push(entry);
          cappedBuckets.set(rule.id, bucket);
        } else {
          violations.push(entry);
        }
      }
    }

    if (ts && AST_EXTS.has(ext)) {
      astFilesChecked += 1;
      violations.push(...runTsAstChecks(ts, full, rel, raw));
    }
  }

  for (const [ruleId, entries] of cappedBuckets.entries()) {
    const cap = BASELINE_CAPS[ruleId];
    if (entries.length <= cap) {
      baselineViolations.push(...entries);
    } else {
      console.error(
        `lint-frontend: baseline regression for [${ruleId}] (${entries.length} > cap ${cap}). Use semantic Tailwind utilities instead.`
      );
      violations.push(...entries);
    }
  }

  if (!ts) {
    console.warn('lint-frontend: skipped TypeScript AST pass (`typescript` module not found in node_modules).');
  }

  if (baselineViolations.length > 0) {
    const counts = new Map();
    for (const v of baselineViolations) {
      counts.set(v.rule, (counts.get(v.rule) ?? 0) + 1);
    }
    const summary = [...counts.entries()]
      .map(([k, n]) => (Object.prototype.hasOwnProperty.call(BASELINE_CAPS, k) ? `${k}=${n}/${BASELINE_CAPS[k]}` : `${k}=${n}`))
      .join(', ');
    const mode = allowBaseline ? ' via --allow-baseline' : ' within baseline caps';
    console.warn(`lint-frontend: allowed ${baselineViolations.length} baseline hit(s) (${summary})${mode}.`);
  }

  if (violations.length > 0) {
    console.error(`lint-frontend: found ${violations.length} violation(s) across ${files.length} files:`);
    for (const v of violations) {
      console.error(`  ${v.file}:${v.line} [${v.rule}] ${v.snippet}`);
    }
    process.exit(1);
  }

  const astNote = ts ? `, TS AST: ${astFilesChecked} files` : ', TS AST: skipped';
  console.log(`lint-frontend: OK (${files.length} files checked${astNote}, 0 violations).`);
}

await main();
