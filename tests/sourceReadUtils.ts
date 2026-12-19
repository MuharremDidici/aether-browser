import fs from 'node:fs';
import path from 'node:path';

const SOURCE_EXTS = new Set(['.rs', '.ts', '.tsx', '.js', '.mjs']);

function collectFilesRecursive(dir: string, exts: ReadonlySet<string>): string[] {
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectFilesRecursive(full, exts));
    } else if (entry.isFile() && exts.has(path.extname(entry.name))) {
      results.push(full);
    }
  }
  return results.sort();
}

/**
 * Reads a source file or, when a module has been decomposed into a directory (`foo.rs` -> `foo/`
 * or thin entry `foo.ts(x)` + sibling directory), recursively reads and concatenates all source
 * files in the directory. Optional `companionDirs` are also appended when present.
 */
export function readSourceOrDir(
  targetPath: string,
  companionDirs: string[] = []
): string {
  const chunks: string[] = [];
  const ext = path.extname(targetPath);
  const stemDir = ext ? targetPath.slice(0, -ext.length) : targetPath;
  const exts = ext ? new Set([ext, ...SOURCE_EXTS]) : SOURCE_EXTS;

  if (fs.existsSync(targetPath)) {
    const stat = fs.statSync(targetPath);
    if (stat.isDirectory()) {
      for (const f of collectFilesRecursive(targetPath, exts)) {
        chunks.push(fs.readFileSync(f, 'utf8'));
      }
    } else {
      chunks.push(fs.readFileSync(targetPath, 'utf8'));
      if (fs.existsSync(stemDir) && fs.statSync(stemDir).isDirectory()) {
        for (const f of collectFilesRecursive(stemDir, exts)) {
          chunks.push(fs.readFileSync(f, 'utf8'));
        }
      }
    }
  } else if (fs.existsSync(stemDir) && fs.statSync(stemDir).isDirectory()) {
    for (const f of collectFilesRecursive(stemDir, exts)) {
      chunks.push(fs.readFileSync(f, 'utf8'));
    }
  } else {
    throw new Error(`readSourceOrDir: neither file nor split directory found for ${targetPath}`);
  }

  for (const extraDir of companionDirs) {
    if (fs.existsSync(extraDir) && fs.statSync(extraDir).isDirectory()) {
      for (const f of collectFilesRecursive(extraDir, exts)) {
        chunks.push(fs.readFileSync(f, 'utf8'));
      }
    }
  }

  return chunks.join('\n');
}

/**
 * Same as `readSourceOrDir`, but excludes `tests.rs` / `/tests/` files and strips
 * `#[cfg(test)]` blocks per file so assertions inspect production code only.
 */
export function readProdSourceOrDir(targetPath: string): string {
  const chunks: string[] = [];
  const ext = path.extname(targetPath);
  const stemDir = ext ? targetPath.slice(0, -ext.length) : targetPath;
  const exts = ext ? new Set([ext, ...SOURCE_EXTS]) : SOURCE_EXTS;

  const pushProd = (filePath: string) => {
    const normalized = filePath.replace(/\\/g, '/');
    const base = path.posix.basename(normalized);
    if (
      base === 'tests.rs' ||
      /^tests_.+\.rs$/.test(base) ||
      base === 'lib_tests.rs' ||
      normalized.includes('/tests/')
    ) {
      return;
    }
    const raw = fs.readFileSync(filePath, 'utf8');
    const testIdx = raw.search(/#\[cfg\(test\)\]/);
    chunks.push(testIdx >= 0 ? raw.slice(0, testIdx) : raw);
  };

  if (fs.existsSync(targetPath)) {
    const stat = fs.statSync(targetPath);
    if (stat.isDirectory()) {
      for (const f of collectFilesRecursive(targetPath, exts)) pushProd(f);
    } else {
      pushProd(targetPath);
      if (fs.existsSync(stemDir) && fs.statSync(stemDir).isDirectory()) {
        for (const f of collectFilesRecursive(stemDir, exts)) pushProd(f);
      }
    }
  } else if (fs.existsSync(stemDir) && fs.statSync(stemDir).isDirectory()) {
    for (const f of collectFilesRecursive(stemDir, exts)) pushProd(f);
  } else {
    throw new Error(`readProdSourceOrDir: neither file nor split directory found for ${targetPath}`);
  }

  return chunks.join('\n');
}
