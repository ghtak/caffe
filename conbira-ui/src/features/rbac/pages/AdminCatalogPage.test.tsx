import { screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { http, HttpResponse } from 'msw'
import { describe, expect, it } from 'vitest'
import { server } from '../../../../test/msw/server'
import { renderWithProviders } from '../../../../test/renderWithProviders'

function session(permissions: string[]) {
  return http.get('*/api/auth/me', () =>
    HttpResponse.json({
      data: { exp: Math.floor(Date.now() / 1000) + 900, user: { permissions } },
    }),
  )
}

describe('contract', () => {
  it('권한 정보를 제출하고 갱신된 목록을 표시한다', async () => {
    const user = userEvent.setup()
    const item = { id: 3, code: 'item.read', name: '항목 조회', description: '조회 권한' }
    let created = false
    let body: unknown
    server.use(
      session(['rbac.read', 'rbac.permission.manage']),
      http.get('*/api/rbac/permissions', () => HttpResponse.json({ data: created ? [item] : [] })),
      http.post('*/api/rbac/permissions', async ({ request }) => {
        body = await request.json()
        created = true
        return HttpResponse.json({ data: item })
      }),
    )
    renderWithProviders('/admin/permissions', 'admin-token')
    await user.click(await screen.findByRole('button', { name: '권한 추가' }))
    const dialog = screen.getByRole('dialog', { name: '권한 추가' })
    await user.type(within(dialog).getByLabelText('코드'), item.code)
    await user.type(within(dialog).getByLabelText('이름'), item.name)
    await user.type(within(dialog).getByLabelText('설명'), item.description)
    await user.click(within(dialog).getByRole('button', { name: '추가' }))
    // 생성 요청 후 새 권한이 목록에 나타난다.
    expect(await screen.findByText(item.name)).toBeVisible()
    expect(body).toEqual({ code: item.code, name: item.name, description: item.description })
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
  it('관리 권한이 없으면 추가 버튼을 표시하지 않는다', async () => {
    server.use(
      session(['rbac.read']),
      http.get('*/api/rbac/permissions', () => HttpResponse.json({ data: [] })),
    )
    renderWithProviders('/admin/permissions', 'admin-token')
    expect(await screen.findByText('등록된 권한이 없습니다.')).toBeVisible()
    expect(screen.queryByRole('button', { name: '권한 추가' })).not.toBeInTheDocument()
  })
})

describe('edge', () => {
  it('중복 코드 오류를 표시하고 입력을 유지한다', async () => {
    const user = userEvent.setup()
    server.use(
      session(['rbac.read', 'rbac.permission.manage']),
      http.get('*/api/rbac/permissions', () => HttpResponse.json({ data: [] })),
      http.post('*/api/rbac/permissions', () =>
        HttpResponse.json({ message: 'Permission code already exists' }, { status: 400 }),
      ),
    )
    renderWithProviders('/admin/permissions', 'admin-token')
    await user.click(await screen.findByRole('button', { name: '권한 추가' }))
    const dialog = screen.getByRole('dialog', { name: '권한 추가' })
    await user.type(within(dialog).getByLabelText('코드'), 'item.read')
    await user.type(within(dialog).getByLabelText('이름'), '항목 조회')
    await user.click(within(dialog).getByRole('button', { name: '추가' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('코드가 중복되었는지')
    expect(within(dialog).getByLabelText('코드')).toHaveValue('item.read')
  })
})

describe('삭제 contract', () => {
  it('삭제를 확인하면 목록에서 권한이 사라진다', async () => {
    const user = userEvent.setup()
    const item = { id: 3, code: 'item.read', name: '항목 조회', description: '' }
    let deleted = false
    server.use(
      session(['rbac.read', 'rbac.permission.manage']),
      http.get('*/api/rbac/permissions', () => HttpResponse.json({ data: deleted ? [] : [item] })),
      http.delete('*/api/rbac/permissions/3', () => {
        deleted = true
        return HttpResponse.json({ code: 'OK' })
      }),
    )
    renderWithProviders('/admin/permissions', 'admin-token')
    await user.click(await screen.findByRole('button', { name: '항목 조회 (item.read) 삭제' }))
    const dialog = screen.getByRole('dialog', { name: '권한 삭제 확인' })
    expect(within(dialog).getByText(/item.read/)).toBeVisible()
    expect(deleted).toBe(false)
    await user.click(within(dialog).getByRole('button', { name: '삭제 확인' }))
    expect(await screen.findByText('등록된 권한이 없습니다.')).toBeVisible()
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})

describe('삭제 edge', () => {
  it('역할에 연결된 권한의 삭제 실패와 해제 방법을 표시한다', async () => {
    const user = userEvent.setup()
    server.use(
      session(['rbac.read', 'rbac.permission.manage']),
      http.get('*/api/rbac/permissions', () =>
        HttpResponse.json({
          data: [{ id: 3, code: 'item.read', name: '항목 조회', description: '' }],
        }),
      ),
      http.delete('*/api/rbac/permissions/3', () =>
        HttpResponse.json({ message: 'Permission is assigned to a role' }, { status: 400 }),
      ),
    )
    renderWithProviders('/admin/permissions', 'admin-token')
    await user.click(await screen.findByRole('button', { name: '항목 조회 (item.read) 삭제' }))
    const dialog = screen.getByRole('dialog', { name: '권한 삭제 확인' })
    await user.click(within(dialog).getByRole('button', { name: '삭제 확인' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('역할에서 권한을 먼저 해제')
    await user.click(within(dialog).getByRole('button', { name: '취소' }))
    expect(screen.getByText('항목 조회')).toBeVisible()
  })
})
