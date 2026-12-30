import { describe, expect, test } from 'bun:test'
import { normalizeDaemonAddress, validateConnectionConfig } from './connection'

describe('normalizeDaemonAddress', () => {
  test('normalizes host, HTTP, and daemon paths', () => {
    expect(normalizeDaemonAddress('host.example:34123')).toBe(
      'ws://host.example:34123',
    )
    expect(normalizeDaemonAddress('https://ion.example/v1?token=nope')).toBe(
      'wss://ion.example',
    )
    expect(normalizeDaemonAddress('HTTP://ION.EXAMPLE/v1')).toBe(
      'ws://ion.example',
    )
  })

  test('rejects unsupported schemes and credentials', () => {
    expect(() => normalizeDaemonAddress('ftp://ion.example')).toThrow()
    expect(() => normalizeDaemonAddress('ws://token@ion.example')).toThrow()
  })

  test('requires a token without putting it in the address', () => {
    expect(() =>
      validateConnectionConfig({ address: 'ion.example', token: '  ' }),
    ).toThrow('token')
    expect(
      validateConnectionConfig({ address: 'ion.example', token: 'secret' }),
    ).toEqual({
      address: 'ws://ion.example',
      token: 'secret',
      remember: false,
    })
  })
})
