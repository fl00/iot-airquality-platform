<!-- Revue hebdomadaire de la validation V1 (docs/V1_VALIDATION.md §4), environ dix minutes.
     Titre : « Revue hebdomadaire AAAA-MM-JJ ». Fermez l'issue une fois la revue faite. -->

```bash
column -s, -t /var/lib/iot-airquality/health.csv | tail -n 25
systemctl show iot-ingestor iot-dashboard -p MemoryCurrent
```

- [ ] Complétude : `completeness_pct` ≥ 99 % chaque jour, pour chaque nœud
- [ ] Paquets perdus (`missing_by_seq`) : quelques-uns par jour au plus ; une régularité est une observation
- [ ] Redémarrages de nœud (`node_reboots`) : 0, ou expliqués
- [ ] Paquets rejetés (`packets_dropped_total`) : 0, ou expliqués
- [ ] Erreurs InfluxDB (`influx_errors_total`) : stables hors pannes connues
- [ ] Échantillons en tampon (`influx_buffered_samples`) : 0
- [ ] Redémarrages de service (`ingestor_restarts`, `dashboard_restarts`) : 0, ou expliqués
- [ ] Mémoire (`MemoryCurrent`) : stable d'une semaine à l'autre, sous 40 Mo (ingestor) et 128 Mo (dashboard)
- [ ] Plausibilité (dashboard, vue 7 jours) : CO2 ≈ 420 ppm après aération ; température à 1 °C d'un thermomètre de référence ; pas de ligne plate
- [ ] Une issue « Observation V1 » ouverte pour chaque point notable
- [ ] Alertes et incidents GitLab de la semaine traités

## Notes

/label ~"type::chore"
/milestone %"V1 - Validation 21 jours"
/epic &2
/iteration [cadence:"Revue hebdomadaire"] --current
