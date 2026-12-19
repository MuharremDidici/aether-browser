import React from 'react';
import { ShieldAlert, ShieldCheck } from 'lucide-react';
import type { SecurityAuditSummary } from '@shared/security-types';
import { useI18n } from '../../../i18n';
import { SettingCard, SettingRow } from '../SettingsPrimitives';

interface SecurityAuditCardProps {
  securityAudit: SecurityAuditSummary | null;
}

export const SecurityAuditCard: React.FC<SecurityAuditCardProps> = ({ securityAudit }) => {
  const { t } = useI18n();
  const auditRows = [
    {
      label: t('settings.auditEd25519'),
      ok: Boolean(securityAudit?.ed25519KeyConfigured),
      okLabel: t('settings.auditConfigured'),
      noLabel: t('settings.auditUnconfigured'),
    },
    {
      label: t('settings.auditAuthenticode'),
      ok: Boolean(securityAudit?.authenticodeSigned),
      okLabel: t('settings.auditConfigured'),
      noLabel: t('settings.auditUnsigned'),
    },
    {
      label: t('settings.auditHelloHardware'),
      ok: Boolean(securityAudit?.helloHardwareBacked),
      okLabel: t('settings.auditConfigured'),
      noLabel: t('settings.auditUnconfigured'),
    },
  ] as const;

  return (
    <SettingCard title={t('error.securitySettings')}>
      <div className="space-y-1">
        {auditRows.map((item) => (
          <SettingRow key={item.label} label={item.label}>
            <span
              className={`inline-flex items-center gap-1.5 px-2.5 py-0.5 rounded-full text-[11px] font-semibold ${
                securityAudit === null
                  ? 'bg-tonal-tile text-chrome-muted shadow-[var(--aether-shadow-rest)]'
                  : item.ok
                    ? 'bg-[var(--aether-tonal-teal-soft)] text-[var(--aether-tonal-on-teal-soft)]'
                    : 'bg-tonal-tile text-chrome-muted shadow-[var(--aether-shadow-rest)]'
              }`}
            >
              {securityAudit === null ? (
                '—'
              ) : (
                <>
                  {item.ok ? (
                    <ShieldCheck className="w-3 h-3 shrink-0" />
                  ) : (
                    <ShieldAlert className="w-3 h-3 shrink-0" />
                  )}
                  <span>{item.ok ? item.okLabel : item.noLabel}</span>
                </>
              )}
            </span>
          </SettingRow>
        ))}
      </div>
    </SettingCard>
  );
};
