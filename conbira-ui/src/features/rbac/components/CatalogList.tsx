import { Link } from '@tanstack/react-router'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { isHTTPError } from 'ky'
import { useState } from 'react'
import { Alert, AlertDescription } from '@/shared/components/ui/Alert'
import { Button } from '@/shared/components/ui/Button'
import { EmptyState } from '@/shared/components/ui/EmptyState'
import { Dialog } from '@/shared/components/ui/Dialog'
import {
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@/shared/components/ui/Table'
import { catalogOptions, deleteCatalogItemOptions, rbacKeys } from '../api/catalog'
import type { Catalog } from '../types/catalog.types'

function catalogErrorMessage(error: unknown) {
  if (isHTTPError(error)) {
    if (error.response.status === 403) return '목록을 조회할 권한이 없습니다.'
    if (error.response.status === 401) return '로그인 세션이 만료되었습니다.'
  }
  return '목록을 불러오지 못했습니다.'
}

export function CatalogList({
  catalog,
  token,
  canManage,
}: {
  catalog: Catalog
  token: string
  canManage: boolean
}) {
  const label = catalog === 'roles' ? '역할' : '권한'
  const list = useQuery(catalogOptions(catalog, token))
  const [selected, setSelected] = useState<{ id: number; code: string; name: string } | null>(null)
  const queryClient = useQueryClient()
  const deletion = useMutation({
    ...deleteCatalogItemOptions(catalog, token),
    onSuccess: () => {
      setSelected(null)
      void queryClient.invalidateQueries({ queryKey: rbacKeys.catalog(catalog) })
    },
  })
  const status = isHTTPError(deletion.error) ? deletion.error.response.status : undefined
  const error =
    status === 400
      ? catalog === 'roles'
        ? '사용자 또는 권한에 연결된 역할은 삭제할 수 없습니다. 연결을 먼저 해제해 주세요.'
        : '역할에 연결된 권한은 삭제할 수 없습니다. 역할에서 권한을 먼저 해제해 주세요.'
      : status === 403
        ? `${label}을 삭제할 권한이 없습니다.`
        : status === 401
          ? '로그인 세션이 만료되었습니다.'
          : status === 404
            ? `이미 삭제된 ${label}입니다. 목록을 새로고침해 주세요.`
            : `${label}을 삭제하지 못했습니다. 다시 시도해 주세요.`

  return (
    <div className="w-full min-w-0">
      {selected && (
        <Dialog
          labelledBy="catalog-delete-title"
          busy={deletion.isPending}
          onClose={() => setSelected(null)}
          className="fixed inset-0 m-auto w-[calc(100%-2rem)] max-w-lg rounded-xl border bg-card p-6 text-card-foreground shadow-xl backdrop:bg-black/50"
        >
          <div className="grid gap-4">
            <h2 id="catalog-delete-title" className="text-lg font-semibold">
              {label} 삭제 확인
            </h2>
            <p>
              ‘{selected.name}’ ({selected.code}) {label}을 삭제할까요?
            </p>
            {deletion.isError && (
              <Alert variant="destructive">
                <AlertDescription>{error}</AlertDescription>
              </Alert>
            )}
            <div className="flex justify-end gap-2">
              <Button
                type="button"
                variant="outline"
                disabled={deletion.isPending}
                onClick={() => setSelected(null)}
              >
                취소
              </Button>
              <Button
                type="button"
                variant="destructive"
                disabled={deletion.isPending}
                onClick={() => deletion.mutate(selected.id)}
              >
                {deletion.isPending ? '삭제 중…' : '삭제 확인'}
              </Button>
            </div>
          </div>
        </Dialog>
      )}
      {list.isPending ? (
        <div role="status" className="rounded-lg border bg-card p-6 text-sm text-muted-foreground">
          목록을 불러오는 중…
        </div>
      ) : list.isError ? (
        <div className="grid justify-items-start gap-2">
          <Alert variant="destructive">
            <AlertDescription>{catalogErrorMessage(list.error)}</AlertDescription>
          </Alert>
          <Button
            variant="outline"
            type="button"
            disabled={list.isFetching}
            onClick={() => void list.refetch()}
          >
            다시 시도
          </Button>
        </div>
      ) : list.data.length === 0 ? (
        <EmptyState>등록된 {label}이 없습니다.</EmptyState>
      ) : (
        <Table className="caption-top wrap-anywhere">
          <TableCaption className="m-0 border-b px-4 py-3 text-left font-semibold text-foreground">
            {label} 목록
          </TableCaption>
          <TableHeader>
            <TableRow>
              <TableHead className="px-4" scope="col">
                코드
              </TableHead>
              <TableHead className="px-4" scope="col">
                이름
              </TableHead>
              <TableHead className="px-4" scope="col">
                설명
              </TableHead>
              {canManage && (
                <TableHead className="px-4" scope="col">
                  관리
                </TableHead>
              )}
            </TableRow>
          </TableHeader>
          <TableBody>
            {list.data.map(({ id, code, name, description }) => (
              <TableRow key={code}>
                <TableCell className="px-4 py-3 whitespace-normal">
                  {catalog === 'roles' ? (
                    <Link
                      className="text-primary underline-offset-4 hover:underline"
                      to="/admin/roles/$roleId"
                      params={{ roleId: String(id) }}
                    >
                      <code>{code}</code>
                    </Link>
                  ) : (
                    <code>{code}</code>
                  )}
                </TableCell>
                <TableCell className="px-4 py-3 font-semibold whitespace-normal">{name}</TableCell>
                <TableCell className="px-4 py-3 whitespace-normal text-muted-foreground">
                  {description}
                </TableCell>
                {canManage && (
                  <TableCell className="px-4 py-3">
                    <Button
                      type="button"
                      variant="outline"
                      aria-label={`${name} (${code}) 삭제`}
                      onClick={() => {
                        deletion.reset()
                        setSelected({ id, code, name })
                      }}
                    >
                      삭제
                    </Button>
                  </TableCell>
                )}
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </div>
  )
}
