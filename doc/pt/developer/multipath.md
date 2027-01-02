<!-- en: ed0797655266f58c -->
# Recepção por vários caminhos (multipath)

O `overseer_fm::multipath::Meter` examina se ondas refletidas mudam o sinal de uma estação de FM. Os métodos são os da Recomendação UIT-R SM.1268-5, Anexo 2, § 1.1, § 2.2 e § 3.1.

O transmissor tem uma amplitude constante. Uma onda refletida chega depois da onda direta. Em algumas frequências ela torna o sinal mais forte, e em outras, mais fraco. A modulação move a frequência, e por isso a amplitude muda. Reflexões fortes causam erros no desvio e nas outras medições de FM.

O resultado diz se o local e a antena são bons para uma medição. Ele não é um limite para a estação.

## Valores

Todos os valores são médias dos últimos 10 s, ou de um tempo menor no início. O primeiro resultado aparece depois de um segundo.

| Valor | Significado | Unidade |
|---|---|---|
| `am_depth` | Profundidade de AM: metade da diferença entre a maior e a menor amplitude em 0,1 s, em relação à amplitude média | % |
| `noise` | A maior parte de `am_depth` que o ruído pode causar | % |
| `curve.response` | Resposta do canal: metade da diferença entre o maior e o menor nível da curva, em relação ao nível na portadora | % |
| `curve.gradient` | Maior inclinação da curva | %/kHz |
| `curve.range_hz` | Menor e maior frequência que a modulação alcançou por tempo suficiente | Hz |

A curva mostra o nível médio em cada frequência. Ela é `None` se a modulação é baixa demais.

## Métodos

**Taxa de amostragem.** A recomendação pede 1 MS/s ou mais. As amostras da estação têm uma taxa de 480 kS/s, e contêm o sinal completo, porque o filtro do [sintonizador](fm-tuner.md) não mantém nada acima de 240 kHz. O medidor calcula duas amostras entre cada duas, para uma taxa de 1,44 MS/s.

**Curva.** O medidor calcula a frequência entre cada duas amostras e a média das suas amplitudes. Ele as coloca em classes de 1 kHz, até 75 kHz da portadora. Uma classe precisa ter 0,5 ms de sinal em um segundo. A média remove quase todo o ruído. O gradiente é a inclinação de uma reta por 10 classes.

**Ruído.** O ruído sempre aumenta a profundidade de AM, porque ela usa a maior e a menor amplitude. O medidor mede as variações da amplitude entre 165 e 200 kHz, onde as reflexões quase não têm efeito. A partir disso, ele calcula os picos do ruído. Sem ruído, a profundidade de AM está entre `am_depth - noise` e `am_depth`.

## Comparação com a condição da UIT

O `overseer_rules::itu::reflections` usa o diagrama de decisão da recomendação (Figura 6):

1. Se a profundidade de AM não é maior que 5 %, as reflexões são suficientemente fracas.
2. Caso contrário, a resposta do canal precisa ser maior que a metade da profundidade de AM. Isso mostra que o atraso é curto, de aproximadamente 10 µs ou menos.
3. Para um atraso curto, o gradiente não pode ser maior que 0,4 %/kHz. Isso equivale a um produto de amplitude e atraso de 64 % µs.

O resultado é `NotSure` nestas condições:

- A medição é mais curta que 10 s.
- Os valores estão perto demais de um limite, por exemplo por causa do ruído.
- As reflexões parecem fracas, mas a largura de `range_hz` é menor que 115 kHz. Sem modulação suficiente, elas não são totalmente visíveis. O valor vem da Figura 7.

`Outside` diz que a recepção não é boa para uma medição. Ruído que não está na estimativa, ou outra estação perto da mesma frequência, também pode ser a causa.

## Uso

1. Crie um `Meter` com `Tuner::sample_rate()`.
2. Depois de cada chamada de `Tuner::process`, chame `process` com `Tuner::station()`.
3. Depois de uma interrupção, chame `restart`. Os segundos completos antes da interrupção ficam no resultado.
4. Para uma nova estação, crie um novo `Meter`. Se você mover a antena, faça o mesmo.

O exemplo `fm-tuner` mostra os valores. Use 11 s ou mais:

```
cargo run --release -p overseer-fm --example fm-tuner -- 104.5 20.7 15
```

Para diminuir as reflexões, mude a altura ou a direção da antena, ou use uma antena com mais diretividade. Depois, meça novamente.

## Exatidão

Os testes usam estações calculadas com reflexões, um receptor com 8 bits e ruído, no nível -3 dB. Eles comparam os resultados com os valores exatos da equação de duas ondas. Os atrasos são de 1,25, 5 e 10 µs, e as amplitudes são de 5, 10 e 20 %.

| Teste | Resultado | Limite no teste |
|---|---|---|
| Resposta do canal | erro menor que 0,1 % | 0,2 % |
| Gradiente | erro menor que 0,006 %/kHz | 0,02 %/kHz e 2 % do valor |
| Profundidade de AM | 0,9 a 1,2 % alta demais, por causa do ruído | a faixa de `noise` |
| Estação estéreo limpa, resposta do canal | 0,04 % | 0,1 % |

Três gravações de uma estação real com um dongle RTL-SDR têm 3 s cada uma. Duas delas não têm sobrecarga: a resposta do canal é de 0,7 % e o gradiente é de 0,07 %/kHz. Isso é a soma dos efeitos do dongle e da recepção. O exemplo usa esses dois valores como a incerteza do dongle, e isso é uma estimativa.

Todos os processadores dão o mesmo resultado.

## Limites conhecidos

- **Um sinal fraco não dá um resultado com certeza.** Com o dongle, só o ruído já dá uma profundidade de AM de 4 a 5 % no nível -13,7 dB. Use o ganho que dá o maior nível sem sobrecarga.
- **A sobrecarga também muda a amplitude.** Nesse caso, o resultado não é correto.
- O gradiente de reflexões com um atraso de mais de 10 µs é baixo demais. A recomendação não usa o gradiente para elas.
- O medidor não mede o atraso, e não corrige o sinal.
- Não houve comparação com um instrumento calibrado, teste com uma estação real com reflexões fortes, nem teste de velocidade em um Raspberry Pi.
