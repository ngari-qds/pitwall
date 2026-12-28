CREATE INDEX alpha_metric_is_by_sharpe
    ON alpha_metric (sharpe DESC, fitness DESC, turnover, alpha_id)
    WHERE period = 'is' AND sharpe IS NOT NULL;
