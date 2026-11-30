import { zodResolver } from '@hookform/resolvers/zod'
import { useMutation, useQueryClient } from '@tanstack/react-query'
import { isHTTPError } from 'ky'
import { useState } from 'react'
import { useForm } from 'react-hook-form'
import { z } from 'zod'
import { Alert, AlertDescription } from '@/shared/components/ui/Alert'
import { Button } from '@/shared/components/ui/Button'
import { Dialog } from '@/shared/components/ui/Dialog'
import { Input } from '@/shared/components/ui/Input'
import { PageHeader } from '@/shared/components/ui/PageHeader'
import { createCatalogItemOptions, rbacKeys } from '../api/catalog'
import { CatalogList } from '../components/CatalogList'
import type { Catalog } from '../types/catalog.types'

const catalogItemFormSchema = z.object({
  code: z.string().trim().min(1, '코드를 입력해 주세요.'),
  name: z.string().trim().min(1, '이름을 입력해 주세요.'),
  description: z.string().trim(),
})
type CatalogItemForm = z.infer<typeof catalogItemFormSchema>

function CreateCatalogItemDialog({
  catalog,
  token,
  onClose,
}: {
  catalog: Catalog
  token: string
  onClose: () => void
}) {
  const label = catalog === 'roles' ? '역할' : '권한'
  const queryClient = useQueryClient()
  const form = useForm<CatalogItemForm>({
    resolver: zodResolver(catalogItemFormSchema),
    defaultValues: { code: '', name: '', description: '' },
  })
  const mutation = useMutation({
    ...createCatalogItemOptions(catalog, token),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: rbacKeys.catalog(catalog) })
      onClose()
    },
  })
  const status = isHTTPError(mutation.error) ? mutation.error.response.status : undefined
  const error =
    status === 400
      ? `${label}을 추가하지 못했습니다. 코드가 중복되었는지 확인해 주세요.`
      : status === 403
        ? `${label}을 추가할 권한이 없습니다.`
        : status === 401
          ? '로그인 세션이 만료되었습니다.'
          : `${label}을 추가하지 못했습니다. 다시 시도해 주세요.`
  return (
    <Dialog
      labelledBy="catalog-create-title"
      busy={mutation.isPending}
      onClose={onClose}
      className="fixed inset-0 m-auto w-[calc(100%-2rem)] max-w-lg rounded-xl border bg-card p-6 text-card-foreground shadow-xl backdrop:bg-black/50"
    >
      <form
        className="grid gap-4"
        onSubmit={form.handleSubmit((values) => mutation.mutate(values))}
      >
        <h2 id="catalog-create-title" className="text-lg font-semibold">
          {label} 추가
        </h2>
        {(['code', 'name', 'description'] as const).map((field) => (
          <div className="grid gap-2" key={field}>
            <label htmlFor={`permission-${field}`} className="text-sm font-medium">
              {field === 'code' ? '코드' : field === 'name' ? '이름' : '설명'}
            </label>
            <Input
              id={`permission-${field}`}
              aria-invalid={!!form.formState.errors[field]}
              {...form.register(field)}
            />
            {form.formState.errors[field] && (
              <p role="alert" className="text-xs text-destructive">
                {form.formState.errors[field]?.message}
              </p>
            )}
          </div>
        ))}
        {mutation.isError && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
        <div className="flex justify-end gap-2">
          <Button type="button" variant="outline" disabled={mutation.isPending} onClick={onClose}>
            취소
          </Button>
          <Button type="submit" disabled={mutation.isPending}>
            {mutation.isPending ? '추가 중…' : '추가'}
          </Button>
        </div>
      </form>
    </Dialog>
  )
}

export function AdminCatalogPage({
  catalog,
  token,
  canManage,
}: {
  catalog: Catalog
  token: string
  canManage: boolean
}) {
  const [open, setOpen] = useState(false)
  const title = catalog === 'roles' ? '역할 관리' : '권한 관리'
  return (
    <section className="mx-auto flex w-full max-w-6xl min-w-0 flex-col gap-6 px-4 py-6 sm:px-6 sm:py-8 lg:px-8">
      <PageHeader
        eyebrow={`관리 / ${title}`}
        title={title}
        description={
          catalog === 'roles'
            ? '계정에 부여할 수 있는 역할과 설명을 확인합니다.'
            : '권한 코드와 각 권한이 허용하는 작업을 확인합니다.'
        }
        actions={
          canManage ? (
            <Button onClick={() => setOpen(true)}>
              {catalog === 'roles' ? '역할' : '권한'} 추가
            </Button>
          ) : undefined
        }
      />
      <CatalogList catalog={catalog} token={token} canManage={canManage} />
      {open && (
        <CreateCatalogItemDialog
          key={catalog}
          catalog={catalog}
          token={token}
          onClose={() => setOpen(false)}
        />
      )}
    </section>
  )
}
