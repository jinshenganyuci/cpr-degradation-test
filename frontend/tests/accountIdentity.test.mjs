import test from 'node:test'
import assert from 'node:assert/strict'
import { accountIdentity } from '../src/accountIdentity.ts'

const account = Object.freeze({ account_id: 'acct-1', name: '', email: 'demo+1@example.org' })

test('blank names use the email prefix and full address without changing the account', () => {
  for (const name of ['', '  ', null, undefined]) {
    assert.deepEqual(accountIdentity({ ...account, name, email: '  demo+1@example.org  ' }, false),
      { title: 'demo+1', email: account.email, label: account.email })
  }
  const other = accountIdentity({ ...account, email: 'demo+1@example.net' }, false)
  assert.notEqual(other.label, accountIdentity(account, false).label)
})

test('custom names are kept without exposing an additional address', () => {
  assert.deepEqual(accountIdentity({ ...account, name: '  工作账号  ' }, false),
    { title: '工作账号', email: '', label: '工作账号' })
})

test('missing email falls back to the account ID and an incomplete address stays on one line', () => {
  for (const email of [undefined, null, '  ']) {
    assert.deepEqual(accountIdentity({ ...account, email }, false),
      { title: 'acct-1', email: '', label: 'acct-1' })
  }
  assert.deepEqual(accountIdentity({ ...account, email: 'demo' }, false),
    { title: 'demo', email: '', label: 'demo' })
})

test('masking also replaces titles and control labels', () => {
  for (const a of [account, { ...account, name: '工作账号' }, { ...account, email: null }]) {
    assert.deepEqual(accountIdentity(a, true), { title: '账户已脱敏', email: '', label: '账户已脱敏' })
  }
})
