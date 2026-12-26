import { describe, expect, it } from 'vitest'
import { findDependencyCycles, runtimeModuleSpecifiers } from './detectCircularDependencies'

describe('runtime dependency analysis', () => {
  it('ignores type-only imports and exports and text in comments', () => {
    const imports = runtimeModuleSpecifiers(`
      import type { A } from './types'
      import { type B, type C } from './more-types'
      export type { D } from './exported-types'
      export { type E } from './other-types'
      // import { fake } from './comment'
      const text = "import './string'"
    `, 'fixture.ts')
    expect(imports).toEqual([])
  })

  it('preserves value, mixed, side-effect and re-export dependencies', () => {
    const imports = runtimeModuleSpecifiers(`
      import './side-effect'
      import DefaultValue, { type A } from './default'
      import { type B, value } from './mixed'
      import * as namespace from './namespace'
      export { type C, value } from './export-mixed'
      export * from './export-all'
    `, 'fixture.ts')
    expect(imports).toEqual(['./side-effect', './default', './mixed', './namespace', './export-mixed', './export-all'])
  })

  it('still reports a cycle between runtime dependencies', () => {
    const graph = new Map([['/src/a.ts', ['/src/b.ts']], ['/src/b.ts', ['/src/a.ts']]])
    expect(findDependencyCycles(graph, '/src')).toEqual([{ cycle: ['a.ts', 'b.ts', 'a.ts'] }])
  })
})
