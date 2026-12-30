import type { Account } from './api'

type Identity = Pick<Account, 'account_id' | 'name' | 'email'>

export function accountIdentity(account: Identity, masked: boolean) {
  if (masked) return { title: '账户已脱敏', email: '', label: '账户已脱敏' }

  const name = account.name?.trim()
  const email = account.email?.trim() || ''
  // 自定义名称仅显示一行。未命名时用完整邮箱区分前缀相同的账号。
  if (name || !email) {
    const title = name || account.account_id
    return { title, email: '', label: title }
  }
  const title = email.split('@')[0] || email
  return { title, email: title === email ? '' : email, label: email }
}
